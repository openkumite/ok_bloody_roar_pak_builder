#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! BR3's arcade mode played through on the ported game, one demo a character (`tests/br3/arcade_*.demo`,
//! `fight::br3::demo`): from the title the run must go through the select, ten fights, the ending's movie and back
//! to the title, with no function of the program left unported on its way.
//!
//! The demos play fair: player 1 is the game's own AI (at its highest skill), no damage is changed, a lost fight is
//! continued (so the fights may be more than ten: one more for each continue).
//!
//! Data-gated: with the BR3 install (`BR3_EXPORT`, else `crates/okb3_export`; skipped without it). Release builds only
//! (a run is about 100000 game frames: some 20 s in release, minutes in debug): `cargo test --release --test
//! br3_arcade`. The same demo becomes a video with `br3demo DATA tests/br3/arcade_yugo.demo --video OUT.mp4`.

use bloody_roar_pak::rules::fight::br3::demo::{Demo, DemoRun, Event};
use bloody_roar_pak::rules::fight::br3::multi::{MultiFight, MultiMode};
use bloody_roar_pak::rules::fight::br3::title::{FightChoice, Screen};
use bloody_roar_pak::rules::fight::br3::{GameFiles, Machine};
use std::path::{Path, PathBuf};

/// The install's files and movies; the memory card in memory.
struct Install(PathBuf);

impl GameFiles for Install {
    fn read(&self, name: &str) -> Option<Vec<u8>> {
        std::fs::read(self.0.join("game/image00").join(name.to_ascii_uppercase())).ok()
    }
    fn movie(&self, name: &str) -> Option<Vec<u8>> {
        std::fs::read(self.0.join("movies").join(format!("{}.PSS", name.to_ascii_uppercase()))).ok()
    }
}

/// The BR3 install, None to skip.
fn install() -> Option<PathBuf> {
    let dir = std::env::var_os("BR3_EXPORT").map(PathBuf::from).unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../okb3_export"));
    dir.join("manifest.json").is_file().then_some(dir)
}

/// The demo `name` played to its end: the run and the program's functions it called that are not ported.
fn play(dir: &Path, name: &str) -> (DemoRun, Vec<u32>) {
    let text = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/bloody_roar/br3").join(name)).expect("the demo");
    let demo = Demo::parse(&text).expect("a valid demo");
    let program = bloody_roar_pak::rules::assets::br3::read_program(dir).expect("the program");
    let mut m = Machine::new(&program, Box::new(Install(dir.to_path_buf()))).expect("the machine");
    let mut run = DemoRun::start(demo, &mut m);
    // End the arcade check on the first return to the title. With the PAL
    // ending's shorter field count, the remaining frames start an attract movie.
    while run.running() {
        run.step(&mut m);
        m.sound_cmds.clear();
        if matches!(run.events.last(), Some(Event::Screen(_, Screen::Title))) && run.events.len() > 1 {
            break;
        }
    }
    let unported = m.unported_calls.keys().copied().collect();
    (run, unported)
}

/// The arcade's whole course in `run`: the select, at least `fights` fights (a continue adds one), the ending's movie, the title last.
fn check_arcade(run: &DemoRun, unported: &[u32], fights: usize) {
    let screens: Vec<Screen> = run
        .events
        .iter()
        .filter_map(|e| match e {
            Event::Screen(_, s) => Some(*s),
            _ => None,
        })
        .collect();
    assert_eq!(screens.first(), Some(&Screen::Title), "the run starts at the title: {:?}", run.events);
    assert_eq!(screens.get(1), Some(&Screen::Select), "the arcade's character select follows: {:?}", run.events);
    assert!(run.fights() >= fights, "the arcade's fights: {:?}", run.events);
    assert_eq!(run.movies(), ["END"], "the ending's movie, once: {:?}", run.events);
    let end = run.events.iter().position(|e| matches!(e, Event::Movie(_, n) if n == "END")).expect("the ending");
    assert!(run.events[end..].iter().any(|e| matches!(e, Event::Screen(_, Screen::Title))), "back to the title after the ending: {:?}", run.events);
    assert!(unported.is_empty(), "program functions not ported: {unported:x?}");
}

#[test]
fn arcade_yugo() {
    if cfg!(debug_assertions) {
        eprintln!("br3_arcade: skipped in a debug build (cargo test --release)");
        return;
    }
    let Some(dir) = install() else {
        eprintln!("br3_arcade: no BR3 install (BR3_EXPORT or crates/okb3_export): skipped");
        return;
    };
    let (run, unported) = play(&dir, "arcade_yugo.demo");
    check_arcade(&run, &unported, 10);
}

/// `n` frames of `m`, pad 1's `held` in the first.
fn frames(m: &mut Machine, n: usize, held: u16) {
    for f in 0..n {
        m.pads_update([Some(if f == 0 { held } else { 0 }), Some(0), None, None]);
        m.front_frame();
        m.sound_cmds.clear();
    }
}

#[test]
fn the_pause_menu_resumes_and_quits() {
    const START: u16 = 0x800;
    const CROSS: u16 = 0x40;
    const UP: u16 = 0x1000;
    const LEFT: u16 = 0x8000;
    const PAUSED: u32 = 0x001f_4058;
    if cfg!(debug_assertions) {
        eprintln!("br3_arcade: skipped in a debug build (cargo test --release)");
        return;
    }
    let Some(dir) = install() else {
        eprintln!("br3_arcade: no BR3 install (BR3_EXPORT or crates/okb3_export): skipped");
        return;
    };
    let program = bloody_roar_pak::rules::assets::br3::read_program(&dir).expect("the program");
    let mut m = Machine::new(&program, Box::new(Install(dir))).expect("the machine");
    assert_eq!([0x20_cce0, 0x20_cce8, 0x20_ccf0, 0x20_cd00, 0x20_cd08].map(|a| m.ram.cstr(a).trim().to_string()), ["QUIT", "YES", "NO", "RESUME", "QUIT"]);
    m.ram.w16(bloody_roar_pak::rules::fight::br3::ram_map::GAME_MODE, 2);
    m.fight_start(FightChoice { fighters: [(1, 0), (2, 0)], stage: 1 });
    frames(&mut m, 1200, 0);
    assert_eq!((m.screen, m.ram.r16(PAUSED)), (Screen::Fight, 0));
    let plain = m.draws.len();
    frames(&mut m, 10, START);
    assert_ne!(m.ram.r16(PAUSED), 0, "START pauses");
    assert!(m.draws.len() > plain, "the menu is drawn");
    frames(&mut m, 30, START);
    assert_eq!(m.ram.r16(PAUSED), 0, "START on RESUME resumes");
    // QUIT (the last item), first left with NO, then YES
    frames(&mut m, 10, START);
    frames(&mut m, 10, UP);
    frames(&mut m, 10, CROSS);
    frames(&mut m, 10, CROSS);
    assert_eq!(m.screen, Screen::Fight, "NO stays");
    assert_ne!(m.ram.r16(PAUSED), 0, "NO goes back to the menu");
    frames(&mut m, 10, CROSS);
    frames(&mut m, 10, LEFT);
    frames(&mut m, 300, CROSS);
    assert!(matches!(m.screen, Screen::Title | Screen::Boot), "YES ends the mode: {:?}", m.screen);
    assert_eq!(m.ram.r16(PAUSED), 0, "the pause ends with it");
    assert!(m.unported_calls.is_empty(), "program functions not ported: {:x?}", m.unported_calls);
}

#[test]
fn the_practice_menu_sets_and_quits() {
    const START: u16 = 0x800;
    const CROSS: u16 = 0x40;
    const UP: u16 = 0x1000;
    const RIGHT: u16 = 0x2000;
    const DOWN: u16 = 0x4000;
    const LEFT: u16 = 0x8000;
    const PAUSED: u32 = 0x001f_4058;
    // what the menu sends the fight: the computer's action (0x11 and up)
    const ACTION: u32 = 0x001f_422c;
    // player 1's record, the fighters' table
    const PLAYERS: u32 = 0x001f_5394;
    const FIGHTERS: u32 = 0x001f_54f8;
    if cfg!(debug_assertions) {
        eprintln!("br3_arcade: skipped in a debug build (cargo test --release)");
        return;
    }
    let Some(dir) = install() else {
        eprintln!("br3_arcade: no BR3 install (BR3_EXPORT or crates/okb3_export): skipped");
        return;
    };
    let program = bloody_roar_pak::rules::assets::br3::read_program(&dir).expect("the program");
    let mut m = Machine::new(&program, Box::new(Install(dir))).expect("the machine");
    m.ram.w16(bloody_roar_pak::rules::fight::br3::ram_map::GAME_MODE, 4);
    m.fight_start(FightChoice { fighters: [(1, 0), (2, 0)], stage: 1 });
    // (in the game the select's scripts run the practice fight: the screen stays the select)
    m.screen = Screen::Select;
    frames(&mut m, 1200, 0);
    frames(&mut m, 10, START);
    assert_ne!(m.ram.r16(PAUSED), 0, "START pauses");
    // ACTION: CROUCH, sent on resuming
    frames(&mut m, 10, DOWN);
    frames(&mut m, 10, RIGHT);
    frames(&mut m, 10, UP);
    frames(&mut m, 1, START);
    assert_eq!(m.ram.r32(ACTION), 0x12, "the opponent told to crouch");
    frames(&mut m, 30, 0);
    assert_eq!(m.ram.r16(PAUSED), 0, "START on RESUME resumes");
    // CHARACTER SELECT: EXIT changes nothing, START begins again with the next fighter
    let chosen = |m: &Machine| m.ram.r16(PLAYERS + 0xa);
    let was = chosen(&m);
    frames(&mut m, 10, START);
    for _ in 0..3 {
        frames(&mut m, 10, UP);
    }
    frames(&mut m, 10, CROSS);
    frames(&mut m, 10, RIGHT);
    frames(&mut m, 10, UP);
    frames(&mut m, 10, CROSS);
    assert_eq!(chosen(&m), was, "EXIT keeps the fighter");
    assert_ne!(m.ram.r16(PAUSED), 0, "EXIT goes back to the menu");
    frames(&mut m, 10, CROSS);
    frames(&mut m, 10, RIGHT);
    frames(&mut m, 10, UP);
    frames(&mut m, 10, UP);
    frames(&mut m, 10, CROSS);
    assert_ne!(chosen(&m), was, "START takes the fighter");
    frames(&mut m, 1200, 0);
    assert_eq!(m.ram.r16(PAUSED), 0, "the pause ended");
    assert!(m.live_tasks() > 0 && matches!(m.screen, Screen::Fight | Screen::Select), "a fight again: {:?}", m.screen);
    let fighter = m.ram.r32(FIGHTERS);
    assert_eq!(m.ram.r16(fighter + 0xe), chosen(&m), "the fighter is the chosen one");
    // QUIT (the last item), YES
    frames(&mut m, 10, START);
    frames(&mut m, 10, UP);
    frames(&mut m, 10, CROSS);
    frames(&mut m, 10, LEFT);
    frames(&mut m, 300, CROSS);
    assert!(matches!(m.screen, Screen::Title | Screen::Boot), "YES ends the mode: {:?}", m.screen);
    assert!(m.unported_calls.is_empty(), "program functions not ported: {:x?}", m.unported_calls);
}

/// Every fighter in both seats and every stage: random play, with nothing left unported on the way.
#[test]
fn every_fighter_and_stage_plays() {
    const FIGHTERS: u32 = 0x001f_54f8;
    const PLAYERS: u32 = 0x001f_5394;
    const STAGE: u32 = 0x001f_52b8;
    if cfg!(debug_assertions) {
        eprintln!("br3_arcade: skipped in a debug build (cargo test --release)");
        return;
    }
    let Some(dir) = install() else {
        eprintln!("br3_arcade: no BR3 install (BR3_EXPORT or crates/okb3_export): skipped");
        return;
    };
    let program = bloody_roar_pak::rules::assets::br3::read_program(&dir).expect("the program");
    // (the disc's 14 fighters and 9 stages; the pairings side by side)
    let pairing = |n: u32| {
        let mut seed = n + 1;
        let mut random = move || {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
            seed >> 16
        };
        let (a, b, stage) = (n % 14 + 1, (n + 4) % 14 + 1, n % 9 + 1);
        let mut m = Machine::new(&program, Box::new(Install(dir.clone()))).expect("the machine");
        // versus, both pads playing: through the select, its picks and stage written over once it runs
        m.ram.w16(bloody_roar_pak::rules::fight::br3::ram_map::GAME_MODE, 3);
        m.select_start();
        let made = |m: &Machine| [0, 4].map(|k| m.ram.r32(FIGHTERS + k)).into_iter().all(|o| o != 0);
        for f in 0..5000 {
            if made(&m) {
                break;
            }
            if f > 200 {
                for (r, ch, costume) in [(PLAYERS, a, n % 3), (PLAYERS + 0x58, b, n / 3 % 3)] {
                    m.ram.w16(r + 0xa, ch as u16);
                    m.ram.w16(r + 0xc, costume as u16);
                }
            }
            m.ram.w16(STAGE, stage as u16);
            let held = if f % 40 == 0 { 0x40 } else { 0 };
            m.pads_update([Some(held), Some(held), None, None]);
            m.front_frame();
            m.sound_cmds.clear();
        }
        let fighters = [0, 4].map(|k| m.ram.r32(FIGHTERS + k)).map(|o| if o == 0 { 0 } else { m.ram.r16(o + 0xe) as u32 });
        let (mut drawn, mut fought) = (0, 0);
        for f in 0..3600 {
            let mut held = || if f % 6 < 4 { [0x1000, 0x2000, 0x4000, 0x8000, 0][random() as usize % 5] | [0x10, 0x20, 0x40, 0x80, 0][random() as usize % 5] } else { 0 };
            m.pads_update([Some(held()), Some(held()), None, None]);
            m.front_frame();
            m.sound_cmds.clear();
            drawn = drawn.max(m.draws3d.len());
            fought += made(&m) as u32;
        }
        // (a match of random play lasts longer than half of this)
        let wrong = !m.unported_calls.is_empty() || drawn < 3 || fighters != [a, b] || fought < 1800;
        wrong.then(|| format!("{a} against {b} on {stage}: made {fighters:?}, fought {fought} frames, {drawn} models, not ported: {:x?}", m.unported_calls))
    };
    let wrong: Vec<String> = std::thread::scope(|s| {
        let pairing = &pairing;
        let runs: Vec<_> = (0..14).map(|n| s.spawn(move || pairing(n))).collect();
        runs.into_iter().filter_map(|r| r.join().expect("the pairing plays")).collect()
    });
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// Versus with two pads from the select to a won fight, and survival quit in its pause.
#[test]
fn versus_plays_and_survival_quits() {
    const START: u16 = 0x800;
    const CROSS: u16 = 0x40;
    const UP: u16 = 0x1000;
    const LEFT: u16 = 0x8000;
    const SQUARE: u16 = 0x80;
    const PAUSED: u32 = 0x001f_4058;
    const FIGHTERS: u32 = 0x001f_54f8;
    if cfg!(debug_assertions) {
        eprintln!("br3_arcade: skipped in a debug build (cargo test --release)");
        return;
    }
    let Some(dir) = install() else {
        eprintln!("br3_arcade: no BR3 install (BR3_EXPORT or crates/okb3_export): skipped");
        return;
    };
    let program = bloody_roar_pak::rules::assets::br3::read_program(&dir).expect("the program");
    for mode in [3u16, 5] {
        let mut m = Machine::new(&program, Box::new(Install(dir.clone()))).expect("the machine");
        m.ram.w16(bloody_roar_pak::rules::fight::br3::ram_map::GAME_MODE, mode);
        m.select_start();
        // both press cross now and then until a fight is on
        let mut fight = 0;
        for f in 0..6000 {
            let held = if f % 40 == 0 { CROSS } else { 0 };
            m.pads_update([Some(held), Some(held), None, None]);
            m.front_frame();
            m.sound_cmds.clear();
            let on = m.ram.r32(FIGHTERS) != 0 && m.ram.r32(FIGHTERS + 4) != 0 && m.draws3d.len() > 2;
            fight = if on { fight + 1 } else { 0 };
            if fight > 600 {
                break;
            }
        }
        assert!(fight > 600, "mode {mode}: no fight, {:?}", m.screen);
        // (both seats a player's in versus: neither fighter the computer's)
        let computers = [0, 4].map(|k| m.ram.r32(m.ram.r32(FIGHTERS + k)) & 2 != 0);
        assert_eq!(computers, [false, mode == 5], "mode {mode}");
        if mode == 3 {
            // player 2 hits player 1, who stands there: the match ends, then the select again
            let mut again = false;
            for f in 0..30000 {
                let held = if f % 12 < 3 { SQUARE } else { LEFT };
                m.pads_update([Some(0), Some(held), None, None]);
                m.front_frame();
                m.sound_cmds.clear();
                again |= matches!(m.screen, Screen::Flow);
                if again && m.screen == Screen::Select {
                    break;
                }
            }
            assert!(again, "the match ends: {:?}", m.screen);
        } else {
            frames(&mut m, 10, START);
            assert_ne!(m.ram.r16(PAUSED), 0, "START pauses");
            frames(&mut m, 10, UP);
            frames(&mut m, 10, CROSS);
            frames(&mut m, 10, LEFT);
            frames(&mut m, 400, CROSS);
            assert!(matches!(m.screen, Screen::Title | Screen::Boot), "YES ends the mode: {:?}", m.screen);
        }
        assert!(m.unported_calls.is_empty(), "mode {mode}: program functions not ported: {:x?}", m.unported_calls);
    }
}

/// START and CROSS on a pad without a fighter leave a 4-fighter fight alone: the arcade's challenger ends the fight.
#[test]
fn no_one_joins_a_multi_battle() {
    const START_CROSS: u16 = 0x840;
    if cfg!(debug_assertions) {
        eprintln!("br3_arcade: skipped in a debug build (cargo test --release)");
        return;
    }
    let Some(dir) = install() else {
        eprintln!("br3_arcade: no BR3 install (BR3_EXPORT or crates/okb3_export): skipped");
        return;
    };
    let program = bloody_roar_pak::rules::assets::br3::read_program(&dir).expect("the program");
    for mode in [MultiMode::Team2v2, MultiMode::FreeForAll] {
        let mut m = Machine::new(&program, Box::new(Install(dir.clone()))).expect("the machine");
        // as the modes' menu starts it (the arcade's game mode, whose challenger this is)
        m.ram.w16(bloody_roar_pak::rules::fight::br3::ram_map::GAME_MODE, 2);
        m.multi_fight_start(MultiFight { mode, fighters: [Some((1, 0)), Some((9, 0)), Some((6, 1)), Some((1, 2))], human: [true, false, false, false], stage: 4 });
        for f in 0..2000 {
            let idle = Some(if f > 900 && f % 100 == 0 { START_CROSS } else { 0 });
            m.pads_update([Some(0), idle, idle, idle]);
            m.front_frame();
            m.sound_cmds.clear();
            assert_eq!(m.screen, Screen::Fight, "{mode:?}: the fight goes on, frame {f}");
        }
        assert!(m.unported_calls.is_empty(), "program functions not ported: {:x?}", m.unported_calls);
    }
}

/// Arena 2's script sends its floor part by part (op 10.15): the floor's four parts, then the water over them.
#[test]
fn arena_2_has_its_floor() {
    if cfg!(debug_assertions) {
        return;
    }
    let Some(dir) = install() else {
        eprintln!("br3_arcade: no BR3 install (BR3_EXPORT or crates/okb3_export): skipped");
        return;
    };
    let program = bloody_roar_pak::rules::assets::br3::read_program(&dir).expect("the program");
    let mut m = Machine::new(&program, Box::new(Install(dir))).expect("the machine");
    m.fight_start(FightChoice { fighters: [(12, 0), (1, 0)], stage: 2 });
    frames(&mut m, 600, 0);
    let floor = m.texset_find("STG/002/0100");
    let parts: Vec<_> = m.draws3d.iter().filter(|d| d.set == floor).map(|d| d.part).collect();
    assert_eq!(parts, [Some(1), Some(2), Some(3), Some(4), Some(0)]);
}

/// L2 takes player 1 to the next enemy and stays there: each of the three in FREE FOR ALL, the two of the other team.
#[test]
fn l2_switches_targets() {
    const L2: u16 = 1;
    if cfg!(debug_assertions) {
        return;
    }
    let Some(dir) = install() else {
        eprintln!("br3_arcade: no BR3 install (BR3_EXPORT or crates/okb3_export): skipped");
        return;
    };
    let program = bloody_roar_pak::rules::assets::br3::read_program(&dir).expect("the program");
    for (mode, enemies) in [(MultiMode::Team2v2, 2), (MultiMode::FreeForAll, 3)] {
        let mut m = Machine::new(&program, Box::new(Install(dir.clone()))).expect("the machine");
        assert!(!m.multi_switches_targets());
        m.multi_fight_start(MultiFight { mode, fighters: [Some((1, 0)), Some((9, 0)), Some((6, 1)), Some((1, 2))], human: [true, false, false, false], stage: 4 });
        frames(&mut m, 600, 0);
        assert!(m.multi_switches_targets());
        let mut seen = Vec::new();
        for _ in 0..enemies {
            frames(&mut m, 2, L2);
            let target = m.multi_target(0);
            frames(&mut m, 20, 0);
            assert_eq!(m.multi_target(0), target, "{mode:?}: the target stays");
            seen.push(target);
        }
        let first = seen[0];
        frames(&mut m, 2, L2);
        assert_eq!(m.multi_target(0), first, "{mode:?}: round to the first");
        seen.sort_unstable();
        seen.dedup();
        assert_eq!(seen.len(), enemies, "{mode:?}: every enemy once");
        assert!(!seen.contains(&None));
    }
}

/// A fight in which a voice ended while the last effect request was number 0: the effects of the fighter of slot 2
/// took it as the start of a throw of no one, the frame took seconds and the game's memory broke.
#[test]
fn a_voice_starts_no_throw() {
    if cfg!(debug_assertions) {
        return;
    }
    let Some(dir) = install() else {
        eprintln!("br3_arcade: no BR3 install (BR3_EXPORT or crates/okb3_export): skipped");
        return;
    };
    let program = bloody_roar_pak::rules::assets::br3::read_program(&dir).expect("the program");
    let mut s = 200u64.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    let mut random = |n: u64| {
        s ^= s << 13;
        s ^= s >> 7;
        s ^= s << 17;
        s % n
    };
    let mut m = Machine::new(&program, Box::new(Install(dir))).expect("the machine");
    for _ in 0..random(50) {
        m.rand();
    }
    m.multi_fight_start(MultiFight { mode: MultiMode::FreeForAll, fighters: [Some((1, 0)), Some((9, 2)), Some((11, 2)), Some((5, 2))], human: [true, false, false, false], stage: 1 });
    let buttons = [0x20, 0x10, 0x40, 0x80, 0x2000, 0x8000, 0x1000, 0x4000];
    let mut held = 0;
    for f in 0..2400 {
        if f % 8 == 0 {
            held = if random(3) == 0 { 0 } else { buttons[random(8) as usize] | buttons[random(8) as usize] };
        }
        m.pads_update([Some(held), Some(0), None, None]);
        let start = std::time::Instant::now();
        m.front_frame();
        m.sound_cmds.clear();
        assert!(start.elapsed().as_millis() < 700, "frame {f} took {:?}", start.elapsed());
    }
}

/// 4-fighter fights where a hold once stood still: a drive of slot 2 whose thrown ball the arena's script took (the
/// first), a drive's holder hit by a third fighter (the second), a lunging grab (0x112) of slot 3 whose opponent another
/// fighter had too (the third). No hold lasts longer than in a fight of two (450 frames), no grab 200.
#[test]
fn a_hold_among_four_fighters_ends() {
    if cfg!(debug_assertions) {
        eprintln!("br3_arcade: skipped in a debug build (cargo test --release)");
        return;
    }
    let Some(dir) = install() else {
        eprintln!("br3_arcade: no BR3 install (BR3_EXPORT or crates/okb3_export): skipped");
        return;
    };
    let program = bloody_roar_pak::rules::assets::br3::read_program(&dir).expect("the program");
    for demo in [
        "start multi team 2,9,11,13 7\nseed 6\nvariety 2\nframes 6400",
        "start multi ffa 11,12,4,7 1\nseed 22\nvariety 2\nframes 3600",
        "start multi ffa 1,11,12,2 6\nseed 117\nvariety 2\nframes 9400",
    ] {
        let mut m = Machine::new(&program, Box::new(Install(dir.clone()))).expect("the machine");
        let mut run = DemoRun::start(Demo::parse(demo).expect("a valid demo"), &mut m);
        let (mut held, mut grabs, mut holds) = ([0; 4], [0; 4], 0);
        while run.running() {
            run.step(&mut m);
            m.sound_cmds.clear();
            for (k, held) in held.iter_mut().enumerate() {
                let f = m.ram.r32(0x1f_54f8 + 4 * k as u32);
                *held = if f != 0 && m.ram.r32(f + 0x128) & 0x4010_0000 != 0 { *held + 1 } else { 0 };
                holds += (*held == 1) as u32;
                assert!(*held < 460, "slot {k} held for {held} frames at {} in {demo:?}", run.frame);
                grabs[k] = if f != 0 && m.ram.r32(f + 0x220) == 0x112 { grabs[k] + 1 } else { 0 };
                assert!(grabs[k] < 200, "slot {k} grabs for {} frames at {} in {demo:?}", grabs[k], run.frame);
            }
        }
        assert!(holds > 4, "holds seen in {demo:?}: {holds}");
    }
}
