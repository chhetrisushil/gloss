//! Opt-in (`GLOSS_OBJDUMP=1`): every arm64 instruction the encoder can make is disassembled
//! by GNU objdump in the arm64 machine and compared with our own text.
//!
//! `cs`/`cc` and `hs`/`lo` are one condition that binutils versions spell differently, so the
//! comparison treats the two spellings as equal in every form that has a condition.

#[path = "objdump_arm64/cmp.rs"]
mod cmp;
mod run_support;
#[path = "objdump_arm64/sweep.rs"]
mod sweep;

use gloss::target::TargetName;
use run_support::TempDir;
use std::io::Write;
use std::process::Command;

/// The command prefix that reaches an arm64 Linux machine with objdump (ruling P14).
fn arm64_runner() -> Option<Vec<String>> {
    run_support::runner_for(TargetName::Arm64Linux)
}

/// What the encoder refuses among the sweep's candidates, by kind. A change in what is
/// refused changes these counts, so it cannot pass unnoticed.
const REFUSALS: [(&str, usize); 5] = [
    ("addlo names sp", 12),
    ("load pair repeats a register", 35),
    ("writeback base is a transfer register", 140),
    ("offset out of range", 450),
    ("xzr or sp misuse", 454),
];

fn assert_refusals_pinned(refused: &[(gloss::target::arm64::inst::A, String)]) {
    let got: Vec<(&str, usize)> = REFUSALS
        .iter()
        .map(|(k, _)| {
            let n = refused
                .iter()
                .filter(|(a, e)| sweep::kind(a, e) == *k)
                .count();
            (*k, n)
        })
        .collect();
    assert_eq!(got, REFUSALS.to_vec(), "refusals by kind");
    assert_eq!(refused.len(), 1091, "all refusals");
}

#[test]
fn the_forms_the_lowering_needs_encode_and_are_swept_and_the_refusals_are_pinned() {
    let (xs, refused) = sweep::sweep();
    for a in sweep::required() {
        gloss::target::arm64::encode::encode(std::slice::from_ref(&a))
            .unwrap_or_else(|e| panic!("{a:?} must encode: {e}"));
        assert!(
            xs.contains(&a),
            "required form missing from the sweep: {a:?}"
        );
    }
    assert_refusals_pinned(&refused);
}

#[test]
fn objdump_agrees_with_the_encoder_on_every_arm64_instruction() {
    if std::env::var_os("GLOSS_OBJDUMP").is_none_or(|v| v != "1") {
        let _ = std::io::stderr().write_all(b"objdump arm64 check skipped: set GLOSS_OBJDUMP=1\n");
        return;
    }
    let Some(runner) = arm64_runner() else {
        panic!(
            "GLOSS_OBJDUMP=1 asks for the check, but there is no arm64 Linux runner (set GLOSS_RUNNER_ARM64)"
        );
    };
    let (xs, refused) = sweep::sweep();
    let rejected = refused.len();
    let mut seen = [0usize; cmp::VARIANTS];
    for x in &xs {
        seen[cmp::index(x)] += 1;
    }
    assert!(
        seen.iter().all(|&n| n > 0),
        "variants the sweep misses: {:?}",
        seen.iter()
            .enumerate()
            .filter(|(_, n)| **n == 0)
            .map(|(i, _)| i)
            .collect::<Vec<_>>()
    );
    let enc = gloss::target::arm64::encode::encode(&xs).expect("the sweep encodes");
    let bytes: Vec<u8> = enc.words.iter().flat_map(|w| w.to_le_bytes()).collect();
    let dir = TempDir::new("objdump-arm64");
    let file = dir.0.join("sweep.bin");
    std::fs::write(&file, &bytes).unwrap();
    let mut argv = runner;
    argv.push("objdump".into());
    let out = Command::new(&argv[0])
        .args(&argv[1..])
        .args(["-D", "-b", "binary", "-m", "aarch64"])
        .arg(&file)
        .output()
        .expect("objdump starts");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let (n, bad) = cmp::compare(&xs, &String::from_utf8_lossy(&out.stdout));
    let _ = writeln!(
        std::io::stderr(),
        "objdump arm64: {n} instructions, {} mismatches, {rejected} candidates the encoder refuses",
        bad.len()
    );
    // One example of each kind: the first word of our text and of objdump's.
    let mut kinds: Vec<(String, &String)> = Vec::new();
    for b in &bad {
        let key = format!(
            "{} {}",
            b.split(' ').next().unwrap_or(""),
            b.split("says \"")
                .nth(1)
                .and_then(|s| s.split(' ').next())
                .unwrap_or("")
        );
        if !kinds.iter().any(|(k, _)| *k == key) {
            kinds.push((key, b));
        }
    }
    assert!(
        bad.is_empty(),
        "{} mismatches of {} kinds: {:#?}",
        bad.len(),
        kinds.len(),
        kinds.iter().map(|(_, b)| b).collect::<Vec<_>>()
    );
}
