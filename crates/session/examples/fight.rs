//! Like `target`, with work worth watching: a few calls deep, with floats. For looking at registers and stack.
use std::hint::black_box;

#[repr(C)]
struct Player {
    hp: f32,
    max: f32,
    armor: f32,
    level: i32,
    name: [u8; 16],
    target: *mut Player,
}

#[inline(never)]
extern "C" fn apply_damage(to: &mut Player, amount: f32, kind: i32) {
    let taken = amount - to.armor * 0.25 + black_box(kind) as f32;
    to.hp -= taken;
    if to.hp < 0.0 {
        to.hp = to.max;
    }
}

#[inline(never)]
extern "C" fn attack(from: &Player, strength: f32) {
    let roll = black_box([strength, 1.5, from.level as f32, 0.5]);
    apply_damage(unsafe { &mut *from.target }, roll[0] * roll[1], 3);
    black_box(&roll);
}

#[inline(never)]
extern "C" fn update_battle(from: &Player, tick: u64) {
    let note = black_box([tick, 0x64, from as *const Player as u64]);
    attack(from, 12.5);
    black_box(&note);
}

fn main() {
    let mut name = [0; 16];
    name[..8].copy_from_slice(b"Cave Rat");
    let rat = Box::into_raw(Box::new(Player {
        hp: 180.0,
        max: 180.0,
        armor: 6.0,
        level: 3,
        name,
        target: std::ptr::null_mut(),
    }));
    name[..8].copy_from_slice(b"Arlen\0\0\0");
    let you = Box::leak(Box::new(Player { hp: 1000.0, max: 1000.0, armor: 20.0, level: 14, name, target: rat }));
    println!(
        "{:X} {:X} {:X} {:X} {:X}",
        you as *const _ as u64,
        rat as u64,
        apply_damage as *const () as u64,
        attack as *const () as u64,
        update_battle as *const () as u64
    );
    for tick in 0..12000 {
        update_battle(black_box(you), tick);
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}
