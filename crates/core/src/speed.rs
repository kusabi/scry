//! Makes a game run faster or slower, by leading Windows' clock functions to code of ours in the game (`speed/code.rs`).
//!
//! Our time is a fixed function of the real time: a list of changes, each with the real time it counts from, our time
//! at that moment, and the speed from then on. It never goes backwards and never jumps:
//!
//! - A change counts from a moment shortly after it was written, where it continues what was before it.
//! - The code reads the clock first and the list afterwards. Who has read a time that a change counts for therefore
//!   finds that change, and who has read an earlier one uses what was valid then, however long it was held up.
//!
//! No thread waits for another, and nothing in the game needs us: it goes on by itself when we are gone.
//!
//! Back at normal speed the game's clock keeps the lead that it has: putting Windows' functions back would make it
//! jump. They are only put back when there is none.

mod code;
use crate::hold;
pub(crate) use code::place;
mod plan;

use crate::Memory;
use crate::process::{Module, Process};
use iced_x86::{BlockEncoder, BlockEncoderOptions, Decoder, DecoderOptions, InstructionBlock};
use plan::{Lead, Plan, plan};
use std::sync::Arc;
use std::time::Duration;
use windows_sys::Win32::Media::timeGetTime;
use windows_sys::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows_sys::Win32::System::SystemInformation::GetTickCount64;

pub const SLOWEST: f64 = 0.01;
pub const FASTEST: f64 = 100.0;

/// The length of the jump at the start of a function.
const JUMP: u64 = 5;
/// How long after it is written a change counts, in milliseconds. Writing takes far less.
const AHEAD: u64 = 100;

// What is where in the block. Version 1: a later Scry may find it in a game that still runs.
const MAGIC: &[u8; 16] = b"scry speed     1";
const NEWEST: u64 = 0x10;
const ASKED: u64 = 0x14;
const COUNT: u64 = 0x18;
const ANCHOR: u64 = 0x20;
const WINDOWS: u64 = 0x28;
const LEADS: u64 = 0x40;
const LEAD_SIZE: u64 = 0x40;
const MOST_LEADS: usize = 16;
const CHANGES: u64 = 0x1000;
/// The code does the same with 3F.
const KEPT: u32 = 64;
const CHANGE_SIZE: u64 = 24;
const CODE: u64 = 0x3000;
const SIZE: usize = 0x4000;
/// Memory is given out in pieces that start at multiples of this.
const GRAIN: u64 = 0x10000;

/// 1 as a speed: they have 32 bits behind the point.
const NORMAL: u64 = 1 << 32;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Clock {
    Counter,
    Ticks,
    Media,
}

impl Clock {
    const ALL: [Clock; 3] = [Clock::Counter, Clock::Ticks, Clock::Media];

    fn of(shape: Shape) -> Clock {
        match shape {
            Shape::Counter => Clock::Counter,
            Shape::Ticks64 | Shape::Ticks32 => Clock::Ticks,
            Shape::Media => Clock::Media,
        }
    }
}

/// How a function gives its answer.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Shape {
    Counter,
    Ticks64,
    /// The lower half of `Ticks64`, and worked out from that.
    Ticks32,
    Media,
}

impl Shape {
    const ALL: [Shape; 4] = [Shape::Counter, Shape::Ticks64, Shape::Ticks32, Shape::Media];
}

/// From a moment on, our time is `start + (real - from) * factor`.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Change {
    from: u64,
    start: u64,
    factor: u64,
}

impl Change {
    const NONE: Change = Change { from: 0, start: 0, factor: NORMAL };

    /// The same as the code in the game does.
    fn at(&self, real: u64) -> u64 {
        let passed = real.saturating_sub(self.from) as u128;
        self.start.wrapping_add(((passed * self.factor as u128) >> 32) as u64)
    }

    fn bytes(&self) -> Vec<u8> {
        [self.from, self.start, self.factor].iter().flat_map(|n| n.to_le_bytes()).collect()
    }
}

/// Our memory in the game.
struct Block {
    at: u64,
    is_64: bool,
    /// `timeGetTime` has 32 bits only. It is counted on from here, which is right for 49 days.
    anchor: u64,
    /// Start and length of the two modules that get the real time.
    windows: Vec<(u64, u64)>,
}

impl Block {
    fn changes(&self, clock: Clock) -> u64 {
        self.at + CHANGES + clock as u64 * KEPT as u64 * CHANGE_SIZE
    }

    fn change(&self, clock: Clock, number: u32) -> u64 {
        self.changes(clock) + (number % KEPT) as u64 * CHANGE_SIZE
    }
}

struct Led {
    lead: Lead,
    /// Where it leads to.
    entry: u64,
}

impl Led {
    fn jump(&self) -> [u8; JUMP as usize] {
        let distance = self.entry.wrapping_sub(self.lead.at + JUMP) as u32;
        let [a, b, c, d] = distance.to_le_bytes();
        [0xe9, a, b, c, d]
    }

    fn stretch(&self) -> (u64, u64) {
        (self.lead.at, self.lead.at + JUMP)
    }
}

/// What makes a game faster or slower. Dropping it changes nothing in the game.
pub struct Speed {
    process: Arc<Process>,
    block: Block,
    led: Vec<Led>,
    /// The latest change, and its number.
    now: [Change; 3],
    newest: u32,
}

/// Why this cannot be a speed.
pub fn check(speed: f64) -> Result<(), String> {
    if speed.is_nan() {
        return Err("The speed has to be a number, such as 1.5".into());
    }
    if speed <= 0.0 {
        return Err("The speed has to be more than 0: a clock that stands still or runs backwards freezes games".into());
    }
    if !(SLOWEST..=FASTEST).contains(&speed) {
        return Err(format!("The speed has to be from {SLOWEST} to {FASTEST}"));
    }
    Ok(())
}

/// Whether what an address belongs to is our block.
fn block_at(process: &Process, address: u64) -> Option<u64> {
    let at = address / GRAIN * GRAIN;
    (process.read_vec(at, MAGIC.len())? == MAGIC).then_some(at)
}

fn frequency() -> u64 {
    let mut out = 0;
    unsafe { QueryPerformanceFrequency(&mut out) };
    out as u64
}

/// The real time by each clock. They are the same in every process.
fn real_time(anchor: u64) -> [u64; 3] {
    let mut counter = 0;
    unsafe {
        QueryPerformanceCounter(&mut counter);
        [counter as u64, GetTickCount64(), anchor + timeGetTime().wrapping_sub(anchor as u32) as u64]
    }
}

/// The code at the start of a function, made to run elsewhere, and then on with the rest.
fn moved(lead: &Lead, to: u64, is_64: bool) -> Result<Vec<u8>, String> {
    let bits = if is_64 { 64 } else { 32 };
    let old: Vec<_> = Decoder::with_ip(bits, &lead.old, lead.at, DecoderOptions::NONE).into_iter().collect();
    let encoded = BlockEncoder::encode(bits, InstructionBlock::new(&old, to), BlockEncoderOptions::NONE);
    let mut out = encoded.map_err(|e| format!("Windows' code cannot be moved: {e}"))?.code_buffer;
    let rest = format!("jmp {:X}", lead.at + lead.old.len() as u64);
    out.extend(code::place(&rest, to + out.len() as u64, is_64, &[])?);
    Ok(out)
}

impl Speed {
    /// What an earlier Scry left in this game, if anything.
    pub fn find(process: &Arc<Process>, modules: &[Module]) -> Option<Speed> {
        match plan(process, modules) {
            Ok(Plan::Ours(at)) => Speed::take_over(process, at),
            _ => None,
        }
    }

    /// Leads the clock functions elsewhere, at normal speed. Changes nothing when it cannot be done safely.
    pub fn install(process: &Arc<Process>, modules: &[Module]) -> Result<Speed, String> {
        if process.pid == std::process::id() {
            return Err("Scry cannot change its own speed: it would hold itself".into());
        }
        let (leads, windows) = match plan(process, modules)? {
            Plan::New { leads, windows } => (leads, windows),
            Plan::Ours(at) => {
                return Speed::take_over(process, at).ok_or_else(|| "what is left in the game cannot be read".into());
            }
        };
        let at = process.alloc(SIZE, Some(leads[0].at)).map_err(|e| format!("no memory in the game: {e}"))?;
        let free = |_: &String| _ = process.free(at);
        let speed = Speed::fill(process, at, leads, windows).inspect_err(free)?;
        if let Err(e) = speed.lead_there() {
            // Unless one of the functions still leads there.
            if speed.starts_with(|led| led.lead.old.clone()) {
                free(&e);
            }
            return Err(e);
        }
        Ok(speed)
    }

    /// Writes everything but the jumps that lead there.
    fn fill(process: &Arc<Process>, at: u64, leads: Vec<Lead>, windows: Vec<(u64, u64)>) -> Result<Speed, String> {
        let is_64 = process.is_64;
        if leads.len() > MOST_LEADS || windows.len() > 2 {
            return Err("there are too many clock functions".into());
        }
        if is_64 && leads.iter().any(|l| l.at.abs_diff(at) > i32::MAX as u64 - SIZE as u64) {
            return Err("Windows' clock functions are too far apart in this game".into());
        }
        // An hour earlier, for a thread that has read the clock long ago.
        let anchor = (1 << 32) + unsafe { timeGetTime() } as u64 - 3_600_000;
        let block = Block { at, is_64, anchor, windows };
        let mut bytes = vec![0; SIZE];
        let mut put = |offset: u64, new: &[u8]| match bytes.get_mut(offset as usize..offset as usize + new.len()) {
            Some(place) => {
                place.copy_from_slice(new);
                Ok(())
            }
            None => Err("the code does not fit".to_string()),
        };
        put(0, MAGIC)?;
        put(COUNT, &(leads.len() as u32).to_le_bytes())?;
        put(ANCHOR, &anchor.to_le_bytes())?;
        for (i, (start, _)) in block.windows.iter().enumerate() {
            put(WINDOWS + i as u64 * 8, &start.to_le_bytes())?;
        }
        for clock in Clock::ALL {
            put(block.change(clock, 0) - at, &Change::NONE.bytes())?;
        }
        // Where the next piece of code goes.
        let after = |start: u64, code: &[u8]| (start + code.len() as u64).next_multiple_of(16);
        let our_time = at + CODE;
        let code = code::our_time(&block, our_time)?;
        put(CODE, &code)?;
        let mut free = after(our_time, &code);
        let mut originals = Vec::new();
        for lead in &leads {
            let code = moved(lead, free, is_64)?;
            put(free - at, &code)?;
            originals.push(free);
            free = after(free, &code);
        }
        let whole = leads.iter().position(|l| l.shape == Shape::Ticks64).ok_or("there is no GetTickCount64")?;
        let mut led = Vec::new();
        for (i, lead) in leads.into_iter().enumerate() {
            let slot = LEADS + i as u64 * LEAD_SIZE;
            let original = if lead.shape == Shape::Ticks32 { originals[whole] } else { originals[i] };
            let entry = free;
            let code = code::entry(&block, lead.shape, at + slot + 0x10, our_time, entry)?;
            put(entry - at, &code)?;
            free = after(entry, &code);
            put(slot, &lead.at.to_le_bytes())?;
            put(slot + 0x08, &(lead.shape as u32).to_le_bytes())?;
            put(slot + 0x0c, &(lead.old.len() as u32).to_le_bytes())?;
            put(slot + 0x10, &original.to_le_bytes())?;
            put(slot + 0x18, &entry.to_le_bytes())?;
            put(slot + 0x20, &lead.old)?;
            led.push(Led { lead, entry });
        }
        process.write(at, &bytes).map_err(|e| format!("cannot write into the game: {e}"))?;
        Ok(Speed { process: process.clone(), block, led, now: [Change::NONE; 3], newest: 0 })
    }

    fn hold(&self) -> Result<hold::Held, String> {
        let stretches: Vec<_> = self.led.iter().map(Led::stretch).collect();
        hold::hold_outside(&self.process, &stretches)
    }

    /// Whether each function starts with what is expected there.
    fn starts_with(&self, wanted: impl Fn(&Led) -> Vec<u8>) -> bool {
        self.led.iter().all(|led| {
            let wanted = wanted(led);
            self.process.read_vec(led.lead.at, wanted.len()) == Some(wanted)
        })
    }

    /// Writes all of them, or none: what was there before comes back if one fails.
    fn write_all(&self, new: impl Fn(&Led) -> Vec<u8>, old: impl Fn(&Led) -> Vec<u8>) -> Result<(), String> {
        for (i, led) in self.led.iter().enumerate() {
            if let Err(e) = self.process.write(led.lead.at, &new(led)) {
                for led in &self.led[..=i] {
                    let _ = self.process.write(led.lead.at, &old(led));
                }
                return Err(format!("Windows' clock functions cannot be changed: {e}"));
            }
        }
        Ok(())
    }

    fn lead_there(&self) -> Result<(), String> {
        let start = |led: &Led| led.lead.old[..JUMP as usize].to_vec();
        let held = self.hold()?;
        if !self.starts_with(|led| led.lead.old.clone()) {
            return Err("something else changed Windows' clock functions at the same moment".into());
        }
        let done = self.write_all(|led| led.jump().to_vec(), start);
        drop(held);
        done
    }

    fn take_over(process: &Arc<Process>, at: u64) -> Option<Speed> {
        let raw = process.read_vec(at, SIZE)?;
        let number = |offset: u64| Some(u64::from_le_bytes(raw.get(offset as usize..)?.get(..8)?.try_into().ok()?));
        let half = |offset: u64| number(offset).map(|n| n as u32);
        let block = Block { at, is_64: process.is_64, anchor: number(ANCHOR)?, windows: Vec::new() };
        let newest = half(NEWEST)?;
        let mut led = Vec::new();
        for i in 0..half(COUNT).filter(|n| *n as usize <= MOST_LEADS)? as u64 {
            let slot = LEADS + i * LEAD_SIZE;
            let length = half(slot + 0x0c)?.min(0x20) as usize;
            let old = raw[slot as usize + 0x20..][..length].to_vec();
            let shape = *Shape::ALL.get(half(slot + 0x08)? as usize)?;
            led.push(Led { lead: Lead { at: number(slot)?, shape, old }, entry: number(slot + 0x18)? });
        }
        let mut now = [Change::NONE; 3];
        for clock in Clock::ALL {
            let slot = block.change(clock, newest) - at;
            let change = Change { from: number(slot)?, start: number(slot + 8)?, factor: number(slot + 16)? };
            now[clock as usize] = change;
        }
        Some(Speed { process: process.clone(), block, led, now, newest })
    }

    /// Changes the speed, without a jump.
    pub fn set(&mut self, speed: f64) -> Result<(), String> {
        check(speed)?;
        let factor = (speed * NORMAL as f64).round() as u64;
        if self.now.iter().all(|change| change.factor == factor) {
            return Ok(());
        }
        let cannot = |e: std::io::Error| format!("cannot write into the game: {e}");
        let ahead = [frequency() * AHEAD / 1000, AHEAD, AHEAD];
        let number = self.newest.wrapping_add(1);
        for _ in 0..20 {
            let now = real_time(self.block.anchor);
            let mut next = self.now;
            for (i, change) in next.iter_mut().enumerate() {
                let from = (now[i] + ahead[i]).max(change.from);
                *change = Change { from, start: change.at(from), factor };
            }
            // Nobody looks at these yet.
            for clock in Clock::ALL {
                let bytes = next[clock as usize].bytes();
                self.process.write(self.block.change(clock, number), &bytes).map_err(cannot)?;
            }
            self.process.write(self.block.at + ASKED, &[0; 4]).map_err(cannot)?;
            // We may have been held up. Then this would count for times that were given out already.
            if real_time(self.block.anchor)[0] > now[0] + ahead[0] / 2 {
                continue;
            }
            self.process.write(self.block.at + NEWEST, &number.to_le_bytes()).map_err(cannot)?;
            self.newest = number;
            self.now = next;
            return Ok(());
        }
        Err("this computer is too busy to change the speed without a jump: try again".into())
    }

    pub fn speed(&self) -> f64 {
        let speed = self.now[0].factor as f64 / NORMAL as f64;
        (speed * 1e6).round() / 1e6
    }

    /// How far the game's clock is ahead of the real one by now, in seconds.
    pub fn ahead(&self) -> f64 {
        let now = real_time(self.block.anchor)[0];
        let change = &self.now[0];
        // A change that does not count yet is so close that it makes no difference to a reader.
        let ours = change.at(now.max(change.from));
        ours.wrapping_sub(now.max(change.from)) as i64 as f64 / frequency() as f64
    }

    /// Whether anything in the game has asked for the time since the last change.
    pub fn was_asked(&self) -> bool {
        self.process.read_vec(self.block.at + ASKED, 4).is_some_and(|b| b != [0; 4])
    }

    /// Puts Windows' functions back as they were, byte for byte, when the game's clock is the real one. Returns
    /// whether it was, else all stays. Our memory stays in the game, as a thread may be in it.
    pub fn remove(&self) -> Result<bool, String> {
        let is_real = |change: &Change| change.factor == NORMAL && change.start == change.from;
        if !self.now.iter().all(is_real) {
            return Ok(false);
        }
        // What the last change ended still counts until then.
        let now = real_time(self.block.anchor);
        if self.now.iter().zip(now).any(|(change, now)| change.from > now) {
            std::thread::sleep(Duration::from_millis(AHEAD + 20));
        }
        let held = self.hold()?;
        if !self.starts_with(|led| led.jump().to_vec()) {
            return Err("another program has changed Windows' clock functions since, so they were left alone".into());
        }
        let done = self.write_all(|led| led.lead.old[..JUMP as usize].to_vec(), |led| led.jump().to_vec());
        drop(held);
        done.map(|()| true)
    }
}
