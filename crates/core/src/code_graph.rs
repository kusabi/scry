//! The jumps and calls that lead from one address to another: the code from the first on, in blocks, and of those
//! only the ones from which the second can be reached.

use crate::Memory;
use iced_x86::{Decoder, DecoderOptions, FlowControl, Instruction};
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};

/// More than this is a graph nobody can read, and the search would go on through all of the program.
const MOST: usize = 20_000;

/// Each read of the game is this long. An instruction at the end of it is read again with the next.
const CHUNK: usize = 2048;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A jump, taken.
    Jump,
    Call,
    /// The next block: after a call, when a jump is not taken, or where a block ends because another begins.
    Next,
}

/// A run of instructions with one way in at the top.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Block {
    pub start: u64,
    /// The first address after it.
    pub end: u64,
    pub count: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Link {
    pub from: usize,
    pub to: usize,
    pub kind: Kind,
}

#[derive(Debug, Default)]
pub struct CodeGraph {
    /// The first is the one at the start address.
    pub blocks: Vec<Block>,
    pub links: Vec<Link>,
    /// Where the end address is in `blocks`. None: no path to it was found, and the blocks are empty.
    pub end: Option<usize>,
    /// How many instructions were looked at.
    pub seen: usize,
    /// The search stopped before it was done.
    pub is_cut: bool,
}

struct Seen {
    len: u64,
    flow: FlowControl,
    /// Where a jump or call that is written in the instruction goes.
    target: Option<u64>,
}

fn direct(i: &Instruction) -> Option<u64> {
    use iced_x86::OpKind::{NearBranch16, NearBranch32, NearBranch64};
    matches!(i.op0_kind(), NearBranch16 | NearBranch32 | NearBranch64).then(|| i.near_branch_target())
}

/// Every instruction that can be run from `start`, by what jumps and calls lead to.
fn explore(memory: &dyn Memory, is_64: bool, start: u64, calls: bool) -> (BTreeMap<u64, Seen>, bool) {
    let mut seen: BTreeMap<u64, Seen> = BTreeMap::new();
    let mut todo = vec![start];
    while let Some(from) = todo.pop() {
        let mut at = from;
        'run: while !seen.contains_key(&at) {
            let mut bytes = vec![0; CHUNK];
            let failed = memory.read_parts(at, &mut bytes);
            bytes.truncate(failed.first().map_or(bytes.len(), |f| f.start));
            let mut decoder = Decoder::with_ip(if is_64 { 64 } else { 32 }, &bytes, at, DecoderOptions::NONE);
            // The last instruction of a chunk may be cut short: it is read again at the start of the next one.
            let usable = bytes.len().saturating_sub(15);
            let whole = bytes.len() < CHUNK;
            while decoder.can_decode() && (whole || decoder.position() < usable) {
                let i = decoder.decode();
                if i.is_invalid() {
                    break 'run;
                }
                at = i.ip();
                if seen.contains_key(&at) {
                    break 'run;
                }
                if seen.len() >= MOST {
                    return (seen, true);
                }
                let flow = i.flow_control();
                let target = direct(&i);
                seen.insert(at, Seen { len: i.len() as u64, flow, target });
                at += i.len() as u64;
                match flow {
                    FlowControl::Next => {}
                    FlowControl::ConditionalBranch => todo.extend(target),
                    FlowControl::Call => todo.extend(target.filter(|_| calls)),
                    FlowControl::UnconditionalBranch => {
                        todo.extend(target);
                        break 'run;
                    }
                    _ => break 'run,
                }
            }
            if decoder.can_decode() && !whole {
                continue;
            }
            break;
        }
    }
    (seen, false)
}

/// The blocks and links from `start` to the block that has `end`. `end` is in the middle of a block as often as not.
pub fn code_graph(memory: &dyn Memory, is_64: bool, start: u64, end: u64) -> CodeGraph {
    graph(memory, is_64, start, Some(end))
}

/// All of the function from `start`: every block that jumps lead to, and no called function. `end` stays None.
pub fn function_graph(memory: &dyn Memory, is_64: bool, start: u64) -> CodeGraph {
    graph(memory, is_64, start, None)
}

fn graph(memory: &dyn Memory, is_64: bool, start: u64, end: Option<u64>) -> CodeGraph {
    let (seen, is_cut) = explore(memory, is_64, start, end.is_some());
    let mut graph = CodeGraph { seen: seen.len(), is_cut, ..CodeGraph::default() };
    let mut leaders: BTreeSet<u64> = BTreeSet::from([start]);
    for (at, i) in &seen {
        let after = at + i.len;
        match i.flow {
            FlowControl::Next => {}
            FlowControl::UnconditionalBranch | FlowControl::ConditionalBranch | FlowControl::Call => {
                leaders.extend(i.target.filter(|t| seen.contains_key(t)));
                leaders.insert(after);
            }
            _ => _ = leaders.insert(after),
        }
    }
    // Cut every run of instructions at the leaders.
    let mut blocks: Vec<Block> = Vec::new();
    let mut last_of: Vec<u64> = Vec::new();
    for (at, i) in &seen {
        let after = at + i.len;
        match blocks.last_mut() {
            Some(b) if b.end == *at && !leaders.contains(at) => {
                b.end = after;
                b.count += 1;
                *last_of.last_mut().unwrap() = *at;
            }
            _ => {
                blocks.push(Block { start: *at, end: after, count: 1 });
                last_of.push(*at);
            }
        }
    }
    let index: HashMap<u64, usize> = blocks.iter().enumerate().map(|(i, b)| (b.start, i)).collect();
    let mut links = Vec::new();
    for (from, (block, last)) in blocks.iter().zip(&last_of).enumerate() {
        let i = &seen[last];
        let mut link = |to: Option<u64>, kind| {
            if let Some(to) = to.and_then(|to| index.get(&to)) {
                links.push(Link { from, to: *to, kind });
            }
        };
        match i.flow {
            FlowControl::Next => link(Some(block.end), Kind::Next),
            FlowControl::UnconditionalBranch => link(i.target, Kind::Jump),
            FlowControl::ConditionalBranch => {
                link(i.target, Kind::Jump);
                link(Some(block.end), Kind::Next);
            }
            FlowControl::Call => {
                link(i.target, Kind::Call);
                link(Some(block.end), Kind::Next);
            }
            _ => {}
        }
    }
    let Some(first) = index.get(&start).copied() else { return graph };
    let Some(goal) = end.map(|end| blocks.iter().position(|b| (b.start..b.end).contains(&end))).unwrap_or(Some(first))
    else {
        return graph;
    };
    let is_whole = end.is_none();
    // Those from which the goal can be reached, going backwards along the links.
    let mut keep = vec![false; blocks.len()];
    keep[goal] = true;
    let mut todo = VecDeque::from([goal]);
    if is_whole {
        keep.fill(true);
        todo.clear();
    }
    while let Some(to) = todo.pop_front() {
        for l in links.iter().filter(|l| l.to == to) {
            if !keep[l.from] {
                keep[l.from] = true;
                todo.push_back(l.from);
            }
        }
    }
    if !keep[first] {
        return graph;
    }
    // And of those, the ones that can be reached from the start.
    let mut reached = vec![false; blocks.len()];
    reached[first] = true;
    let mut todo = VecDeque::from([first]);
    while let Some(from) = todo.pop_front() {
        for l in links.iter().filter(|l| l.from == from && keep[l.to]) {
            if !reached[l.to] {
                reached[l.to] = true;
                todo.push_back(l.to);
            }
        }
    }
    let mut order: Vec<usize> = (0..blocks.len()).filter(|i| reached[*i] && keep[*i]).collect();
    order.sort_by_key(|i| (*i != first, *i));
    let new: HashMap<usize, usize> = order.iter().enumerate().map(|(n, old)| (*old, n)).collect();
    graph.blocks = order.iter().map(|old| blocks[*old]).collect();
    graph.links = links
        .iter()
        .filter_map(|l| Some(Link { from: *new.get(&l.from)?, to: *new.get(&l.to)?, kind: l.kind }))
        .collect();
    graph.end = new.get(&goal).copied().filter(|_| !is_whole);
    graph
}
