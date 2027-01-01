//! Something harmless to attach to while trying Scry out: counts down and prints its addresses.

use std::sync::atomic::{AtomicPtr, Ordering};

#[repr(C)]
struct Stats {
    strength: i32,
    agility: i32,
    luck: f32,
}

#[repr(C)]
struct Player {
    hp: i32,
    max: i32,
    name: [u8; 16],
    position: [f32; 3],
    level: i16,
    team: i16,
    stats: Box<Stats>,
    target: *const Player,
    rest: [i32; 48],
}

/// Where a way through pointers can start.
static YOU: AtomicPtr<Player> = AtomicPtr::new(std::ptr::null_mut());

fn player(hp: i32, name: &str, team: i16, target: *const Player) -> Box<Player> {
    let mut bytes = [0; 16];
    bytes[..name.len()].copy_from_slice(name.as_bytes());
    let stats = Box::new(Stats { strength: hp / 40, agility: 17, luck: 0.25 });
    let position = [118.25, 4.0, -62.75 + hp as f32];
    Box::new(Player { hp, max: 1000, name: bytes, position, level: 14, team, stats, target, rest: [0; 48] })
}

fn main() {
    let enemies = [player(180, "Cave Rat", 2, std::ptr::null()), player(240, "Mole", 2, std::ptr::null())];
    let mut you = player(1000, "Arlen", 1, &raw const *enemies[0]);
    YOU.store(&raw mut *you, Ordering::Relaxed);
    // The first is a place to find the player at.
    let place = Box::new([&raw const *you as u64, 2]);
    for at in
        [&raw const *you as u64, &raw const *place as u64, &raw const *enemies[0] as u64, &raw const *enemies[1] as u64]
    {
        println!("{at:X}");
    }
    for _ in 0..600 {
        std::thread::sleep(std::time::Duration::from_millis(500));
        you.hp -= 1;
        std::hint::black_box((&mut you, &place, &enemies));
    }
}
