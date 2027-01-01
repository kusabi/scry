//! What calls a function while the game runs, and the calls before that one.
//!
//! At the first line of a function the return address is on top of the stack, so who called is known at once. The calls
//! before that take longer. A stack that has the same return addresses at the same places as one from before came the
//! same way, which is quick to see. Only another one is looked into, in a thread of its own, so that the game does not
//! wait for it.

use super::*;
use crate::calls::{Call, trace};
use crate::code::target;
use crate::moment::{call_before, decode};
use crate::origin::{Code, Origin};
use crate::process::{Module, Region};
use iced_x86::{FlowControl, Mnemonic};
use std::sync::mpsc::{SyncSender, TryRecvError, TrySendError, sync_channel};

/// How a function was entered by the call that it will return to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Entered {
    Directly,
    /// Only the running game knew where the call goes. A jump may lie between, there is no telling.
    Pointer,
    /// The call went to this address, and the code there jumped on.
    Jump(u64),
    /// Nobody called: what is on top of the stack does not come right after a call.
    Unknown,
}

/// One place that called. Its address and how often are in the [`Hit`] with the same number.
#[derive(Clone, Debug)]
pub struct Caller {
    /// 0 for all times that nobody called.
    pub returns_to: u64,
    pub entered: Entered,
    /// The function that the call is in. None as long as it is not known.
    pub function: Option<Origin>,
    /// In the order they were found.
    pub ways: Vec<Way>,
    /// So many times it was another way, after there were [`MOST_WAYS`].
    pub left_out: u64,
    is_looked_up: bool,
}

/// The calls that led to a function, the latest first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Way {
    pub calls: Vec<Call>,
    /// There may be more before them: only so much of the stack is copied.
    pub is_cut: bool,
    pub count: u64,
}

/// Kept of one caller.
pub const MOST_WAYS: usize = 32;
/// Stacks that wait to be looked into. Each is a few KB.
const QUEUE: usize = 1024;
/// How long code and modules are taken to stay as they are.
const FRESH: Duration = Duration::from_secs(2);
/// Of each second, how much the game may stand still for such a watch before it turns itself off.
const MOST_HELD: Duration = Duration::from_millis(250);
/// A single hit counts for no more than this. It takes longer only when the computer is busy with something else.
const MOST_EACH: Duration = Duration::from_micros(1500);
/// What a report takes besides our own part, as long as it is not measured.
const WINDOWS: Duration = Duration::from_micros(20);
/// It is measured once in so many hits.
const MEASURED: u32 = 32;

impl Way {
    fn has(call: &Call, stack: &[u8], size: usize) -> bool {
        let there = stack.get(call.offset..call.offset + size);
        there.is_some_and(|raw| raw == &call.returns_to.to_le_bytes()[..size])
    }

    /// Whether a stack has all these calls. What else is on it may be left from earlier ones.
    fn fits(&self, stack: &[u8], size: usize) -> bool {
        self.calls.iter().all(|call| Self::has(call, stack, size))
    }

    /// Whether this is the other one with things in it that only looked like calls: this time they were not there.
    fn cleans(&self, other: &Way) -> bool {
        let is_in =
            |c: &Call, way: &Way| way.calls.iter().any(|o| (o.offset, o.returns_to) == (c.offset, c.returns_to));
        self.calls.iter().all(|c| is_in(c, other)) && other.calls.iter().all(|c| !c.is_certain || is_in(c, self))
    }
}

impl Caller {
    /// Counts a way that was worked out.
    fn place(&mut self, mut new: Way) {
        let mut at = None;
        for i in (0..self.ways.len()).rev() {
            if new.cleans(&self.ways[i]) {
                new.count += self.ways[i].count;
                if let Some(at) = at.replace(i) {
                    self.ways.remove(at);
                }
            }
        }
        match at {
            Some(at) => self.ways[at] = new,
            None if self.ways.len() < MOST_WAYS => self.ways.push(new),
            None => self.left_out += new.count,
        }
    }

    fn count(&mut self, stack: &[u8], size: usize) -> bool {
        let known = self.ways.iter_mut().find(|way| way.fits(stack, size));
        known.map(|way| way.count += 1).is_some()
    }

    /// Whether a stack that is like none before can still tell something.
    fn wants_more(&self) -> bool {
        self.ways.len() < MOST_WAYS || self.ways.iter().any(|way| way.calls.iter().any(|c| !c.is_certain))
    }
}

/// The call that a function returns to, and how it got from there to `address`.
fn entered(memory: &dyn Memory, returns_to: u64, is_64: bool, address: u64) -> Option<(u64, Entered)> {
    let at = call_before(memory, returns_to, is_64)?;
    let call = decode(memory, at, is_64)?;
    let entered = match target(&call).filter(|_| call.flow_control() == FlowControl::Call) {
        Some(to) if to == address => Entered::Directly,
        Some(to) => Entered::Jump(to),
        None => Entered::Pointer,
    };
    Some((at, entered))
}

/// How long the game waits for a report to get to us and for the answer to get back. That is most of what a hit costs,
/// and many times more while the computer is busy. A thread that reports after a single instruction shows it.
pub(super) struct Pace {
    /// On average, lately.
    wait: Duration,
    hits: u32,
    /// The thread that is to report, and since when.
    sent: Option<(u32, Instant)>,
}

impl Default for Pace {
    fn default() -> Pace {
        Pace { wait: WINDOWS, hits: 0, sent: None }
    }
}

impl Pace {
    pub(super) fn reported(&mut self, thread: u32, at: Instant) {
        if let Some((_, since)) = self.sent.take_if(|sent| sent.0 == thread) {
            self.wait = (self.wait * 3 + (at - since).min(MOST_EACH)) / 4;
        }
    }
}

/// A stack that came another way than those before.
pub(super) struct Job {
    watch: Arc<Watch>,
    returns_to: u64,
    moment: Arc<Moment>,
}

impl std::fmt::Debug for Watch {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(
            f,
            "{:?} of {:X}, {} times, held {:?}",
            self.access,
            self.address,
            self.count(),
            locked(&self.load).map(|l| l.1)
        )
    }
}

impl Watch {
    /// For [`Access::Callers`]: more about each hit, in the same order.
    pub fn callers(&self) -> Vec<Caller> {
        locked(&self.callers).clone()
    }

    /// It has turned itself off, because it slowed the game down too much.
    pub fn was_too_much(&self) -> bool {
        self.too_much.load(Relaxed)
    }

    /// Before it starts.
    pub(super) fn forget_load(&self) {
        self.too_much.store(false, Relaxed);
        *locked(&self.load) = None;
    }

    /// The game stood still for so long. Returns whether that is too much.
    fn add_load(&self, held: Duration) -> bool {
        let mut load = locked(&self.load);
        let (since, sum) =
            load.filter(|l| l.0.elapsed() < Duration::from_secs(1)).unwrap_or((Instant::now(), Duration::ZERO));
        *load = Some((since, sum + held));
        sum + held > MOST_HELD
    }
}

impl Debugger<'_> {
    /// Someone got to the first line of a function.
    pub(super) fn note_caller(&mut self, watch: &Arc<Watch>, moment: &Moment) {
        self.charged.push(watch.clone());
        let last = Arc::new(Moment { is_before: true, ..moment.clone() });
        let size = self.process.pointer_size();
        let top = last.slots(size).next().unwrap_or(0);
        // Without a call there could be any number.
        if self.known.len() > 1 << 16 {
            self.known.clear();
        }
        let key = (Arc::as_ptr(watch) as usize, top);
        let is_new_way = {
            let mut hits = locked(&watch.hits);
            let mut callers = locked(&watch.callers);
            let found = *self.known.entry(key).or_insert_with(|| {
                let found = entered(&*self.process, top, self.process.is_64, watch.address);
                let returns_to = found.map_or(0, |_| top);
                let old = callers.iter().position(|c| c.returns_to == returns_to);
                if old.is_none() && hits.len() < MOST_PLACES {
                    let (address, entered) = found.unwrap_or((0, Entered::Unknown));
                    hits.push(Hit { address, does: MemoryUse::default(), count: 0, last: last.clone() });
                    let (function, ways) = (None, Vec::new());
                    callers.push(Caller { returns_to, entered, function, ways, left_out: 0, is_looked_up: false });
                    return Some(hits.len() - 1);
                }
                old
            });
            let Some(at) = found else { return };
            hits[at].count += 1;
            hits[at].last = last.clone();
            let caller = &mut callers[at];
            if caller.returns_to == 0 || caller.count(&last.stack, size) {
                false
            } else {
                let wants_more = caller.wants_more();
                caller.left_out += !wants_more as u64;
                wants_more
            }
        };
        if is_new_way {
            let process = &self.process;
            let queue = self.tracer.get_or_insert_with(|| Tracer::start(process.clone()));
            // When it cannot keep up this one is only counted: the game must not wait.
            let job = Job { watch: watch.clone(), returns_to: top, moment: last };
            if let Err(TrySendError::Disconnected(_)) = queue.try_send(job) {
                self.tracer = None;
            }
        }
    }

    /// The thread is about to go on. Now and then it is asked to report once more right away.
    pub(super) fn take_pace(&mut self, thread: u32) {
        let Some(at) = self.charged.first().map(|w| w.address) else { return };
        self.pace.hits = self.pace.hits.wrapping_add(1);
        // The first one says at once how things are.
        let is_time = self.pace.hits % MEASURED == 1;
        // One in the code is passed that way every time, and by now the thread may be behind it.
        let is_free = self.pass.is_none()
            && self.way.is_none()
            && !self.leaves
            && !self.is_planted(at)
            && !self.trapped.contains(&thread);
        if is_time && is_free && self.is_plain(at) {
            self.set_flags(thread, at, true);
        }
        if self.trapped.contains(&thread) {
            self.pace.sent = Some((thread, Instant::now()));
        }
    }

    /// Whether an instruction only does its work and goes on to the next one, so that a thread can well report after it.
    fn is_plain(&self, at: u64) -> bool {
        decode(&*self.process, at, self.process.is_64).is_some_and(|i| {
            i.flow_control() == FlowControl::Next && !i.is_privileged() && !i.is_stack_instruction()
                || matches!(i.mnemonic(), Mnemonic::Push | Mnemonic::Sub)
        })
    }

    /// The game stood still for so long because of what was just noted.
    pub(super) fn charge(&mut self, held: Duration) {
        for watch in &self.charged {
            if watch.is_running() && watch.add_load((held + self.pace.wait).min(MOST_EACH)) {
                watch.too_much.store(true, Relaxed);
                watch.running.store(false, Relaxed);
                locked(&self.shared.wanted).retain(|w| !Arc::ptr_eq(w, watch));
                self.shared.revision.fetch_add(1, Relaxed);
            }
        }
        // Its other half is still to come: the thread has to get past the breakpoint in the code.
        if self.pass.is_none() {
            self.charged.clear();
        }
    }
}

/// Pages of the game's code, which hardly ever change. Reading them again for every call takes most of the time.
struct Kept<'a> {
    process: &'a Process,
    pages: Mutex<HashMap<u64, Option<Vec<u8>>>>,
}

const PAGE: u64 = 0x1000;

impl Memory for Kept<'_> {
    fn read(&self, address: u64, buffer: &mut [u8]) -> bool {
        let mut pages = locked(&self.pages);
        let mut done = 0;
        while done < buffer.len() {
            let Some(at) = address.checked_add(done as u64) else { return false };
            let (page, from) = (at & !(PAGE - 1), (at % PAGE) as usize);
            let bytes = pages.entry(page).or_insert_with(|| self.process.read_vec(page, PAGE as usize));
            let Some(bytes) = bytes else { return false };
            let len = (buffer.len() - done).min(PAGE as usize - from);
            buffer[done..done + len].copy_from_slice(&bytes[from..from + len]);
            done += len;
        }
        true
    }
}

/// Works out the calls that led to a function. Ends by itself once nobody can send it anything any more.
struct Tracer {
    process: Arc<Process>,
    modules: Arc<Vec<Module>>,
    regions: Vec<Region>,
}

impl Tracer {
    fn start(process: Arc<Process>) -> SyncSender<Job> {
        let (send, jobs) = sync_channel(QUEUE);
        std::thread::spawn(move || {
            let mut tracer = Tracer { process, modules: Arc::default(), regions: Vec::new() };
            // Which functions the callers are in can wait until all stacks are done.
            let mut waiting = Vec::new();
            while tracer.run(&jobs, &mut waiting) {}
        });
        send
    }

    /// With all that is read of the game kept for a while. False when it is over.
    fn run(&mut self, jobs: &Receiver<Job>, waiting: &mut Vec<Job>) -> bool {
        let next = |waiting: &mut Vec<Job>| match jobs.try_recv() {
            Ok(job) => Some((job, true)),
            Err(TryRecvError::Empty) if waiting.is_empty() => jobs.recv().ok().map(|job| (job, true)),
            Err(_) => waiting.pop().map(|job| (job, false)),
        };
        let Some(mut job) = next(waiting) else { return false };
        self.modules = Arc::new(self.process.modules().unwrap_or_default());
        self.regions = self.process.regions();
        let process = self.process.clone();
        let kept = Kept { process: &process, pages: Mutex::default() };
        let since = Instant::now();
        loop {
            match job {
                (job, true) => {
                    if self.follow(&kept, &job) {
                        waiting.push(job);
                    }
                }
                (job, false) => self.look_up(&kept, &job),
            }
            if since.elapsed() > FRESH {
                return true;
            }
            job = match next(waiting) {
                Some(job) => job,
                None => return false,
            };
        }
    }

    /// Returns whether it is not known yet which function the caller is in.
    fn follow(&self, memory: &Kept, job: &Job) -> bool {
        let is_64 = self.process.is_64;
        let size = self.process.pointer_size();
        let with = |act: &mut dyn FnMut(&mut Caller) -> bool| {
            locked(&job.watch.callers).iter_mut().find(|c| c.returns_to == job.returns_to).is_some_and(act)
        };
        // Those before it in the queue have often settled it.
        if with(&mut |caller| caller.count(&job.moment.stack, size)) {
            return false;
        }
        let way = Some(self.way(memory, job, is_64));
        with(&mut |caller| {
            way.clone().into_iter().for_each(|way| caller.place(way));
            !std::mem::replace(&mut caller.is_looked_up, true)
        })
    }

    fn way(&self, memory: &Kept, job: &Job, is_64: bool) -> Way {
        let is_code = |at: u64| {
            let after = self.regions.partition_point(|r| r.base <= at);
            self.regions[..after].last().is_some_and(|r| r.executable && at - r.base < r.size)
        };
        let (mut calls, is_whole) = trace(memory, &self.modules, is_64, &job.moment, is_code);
        // This one is known without any tables.
        calls.retain(|c| c.offset != 0);
        calls.insert(0, Call { offset: 0, returns_to: job.returns_to, is_certain: true });
        Way { calls, is_cut: !is_whole && job.moment.stack.len() >= STACK, count: 1 }
    }

    fn look_up(&self, memory: &Kept, job: &Job) {
        let Some(at) = call_before(memory, job.returns_to, self.process.is_64) else { return };
        let (modules, regions, is_64) = (&self.modules, &self.regions[..], self.process.is_64);
        let function = Code { memory, modules, regions, compiled: None, is_64 }.near(at, &|| false);
        if let Some(caller) = locked(&job.watch.callers).iter_mut().find(|c| c.returns_to == job.returns_to) {
            caller.function = function;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn way(calls: &[(usize, u64)], certain: usize) -> Way {
        let call = |(i, c): (usize, &(usize, u64))| Call { offset: c.0, returns_to: c.1, is_certain: i < certain };
        Way { calls: calls.iter().enumerate().map(call).collect(), is_cut: false, count: 1 }
    }

    fn caller() -> Caller {
        let (function, ways) = (None, Vec::new());
        Caller { returns_to: 5, entered: Entered::Directly, function, ways, left_out: 0, is_looked_up: false }
    }

    #[test]
    fn what_was_left_behind_makes_no_way_of_its_own() {
        let mut c = caller();
        // The 7 and the 8 are there only now and then, so they were no calls.
        c.place(way(&[(0, 5), (8, 7), (32, 9)], 1));
        c.place(way(&[(0, 5), (16, 8), (32, 9)], 1));
        assert_eq!(c.ways.len(), 2, "either could be real so far");
        c.place(way(&[(0, 5), (32, 9)], 1));
        assert_eq!(c.ways, [Way { count: 3, ..way(&[(0, 5), (32, 9)], 1) }]);
        // Certain ones are never taken for that.
        let mut c = caller();
        c.place(way(&[(0, 5), (8, 7), (32, 9)], 3));
        c.place(way(&[(0, 5), (32, 9)], 2));
        assert_eq!(c.ways.len(), 2);
    }

    #[test]
    fn a_stack_is_known_by_the_places_of_its_calls() {
        let stack: Vec<u8> = [5u32, 1, 9, 2].iter().flat_map(|v| v.to_le_bytes()).collect();
        assert!(way(&[(0, 5), (8, 9)], 1).fits(&stack, 4));
        assert!(!way(&[(0, 5), (4, 9)], 1).fits(&stack, 4) && !way(&[(0, 5), (16, 9)], 1).fits(&stack, 4));
    }

    #[test]
    fn only_so_many_ways_are_kept() {
        let mut c = caller();
        (0..MOST_WAYS as u64 + 3).for_each(|i| c.place(way(&[(0, 5), (8, 10 + i)], 2)));
        assert_eq!((c.ways.len(), c.left_out, c.wants_more()), (MOST_WAYS, 3, false));
    }

    #[test]
    fn says_how_a_function_was_entered() {
        struct Bytes(Vec<u8>);
        impl Memory for Bytes {
            fn read(&self, address: u64, out: &mut [u8]) -> bool {
                let at = address.wrapping_sub(0x1000) as usize;
                self.0.get(at..at.wrapping_add(out.len())).map(|b| out.copy_from_slice(b)).is_some()
            }
        }
        // 1010: call 1100; 1020: call 1200; 1030: call [rax+10]
        let mut code = vec![0x90; 0x400];
        code[0x10..0x15].copy_from_slice(&[0xe8, 0xeb, 0, 0, 0]);
        code[0x20..0x25].copy_from_slice(&[0xe8, 0xdb, 1, 0, 0]);
        code[0x30..0x33].copy_from_slice(&[0xff, 0x50, 0x10]);
        let memory = Bytes(code);
        for is_64 in [true, false] {
            let at = |returns_to| entered(&memory, returns_to, is_64, 0x1100);
            assert_eq!(at(0x1015), Some((0x1010, Entered::Directly)));
            assert_eq!(at(0x1025), Some((0x1020, Entered::Jump(0x1200))));
            assert_eq!(at(0x1033), Some((0x1030, Entered::Pointer)));
            assert_eq!(at(0x1040), None);
        }
    }
}
