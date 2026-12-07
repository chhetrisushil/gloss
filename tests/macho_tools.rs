//! An opt-in check on an arm64 Mac against Apple's own tools (B19): `codesign`, `otool` and
//! `dyld_info` agree with what the Mach-O writer meant. Set `GLOSS_MACHO=1` to run it.

use gloss::target::TargetName;
use gloss::target::arm64::macos::IMPORTS;
use gloss::testrun::PrivateDir;
use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;

/// The load commands in the order the writer emits them: the five segments, then the rest.
const COMMANDS: [&str; 14] = [
    "LC_SEGMENT_64",
    "LC_SEGMENT_64",
    "LC_SEGMENT_64",
    "LC_SEGMENT_64",
    "LC_SEGMENT_64",
    "LC_DYLD_CHAINED_FIXUPS",
    "LC_SYMTAB",
    "LC_DYSYMTAB",
    "LC_LOAD_DYLINKER",
    "LC_UUID",
    "LC_BUILD_VERSION",
    "LC_MAIN",
    "LC_LOAD_DYLIB",
    "LC_CODE_SIGNATURE",
];

const TABLE_SAVE: &str = "record Row\n  name as text\n\ntable rows of Row in \"rows.csv\"\n\nfeature start\n  load rows\n  save rows\n";
const TESTED: &str = "feature start\n  show 1\n\ntest \"t\"\n  expect 1 is 1\n";

fn tool(program: &str, args: &[&str], exe: &Path) -> String {
    let out = Command::new(program).args(args).arg(exe).output().unwrap();
    assert!(
        out.status.success(),
        "{program}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

/// Builds `source` with the `gloss` binary into `dir`, as `name`, and returns the executable.
fn built(dir: &Path, name: &str, source: &str, allow: &[&str]) -> std::path::PathBuf {
    let file = dir.join(format!("{name}.gloss"));
    std::fs::write(&file, source).unwrap();
    let mut args = vec!["build", file.to_str().unwrap(), "--target", "arm64-macos"];
    for a in allow {
        args.extend(["--allow", a]);
    }
    let out = Command::new(env!("CARGO_BIN_EXE_gloss"))
        .args(&args)
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    dir.join(name)
}

/// Checks one executable; returns how many rebases `dyld_info -fixups` lists.
fn check(exe: &Path) -> usize {
    tool("codesign", &["-v", "--strict"], exe);
    let load = tool("otool", &["-l"], exe);
    let commands: Vec<&str> = load
        .lines()
        .filter_map(|l| l.trim().strip_prefix("cmd "))
        .collect();
    assert_eq!(commands, COMMANDS, "{exe:?}");
    let fixups = tool("dyld_info", &["-fixups"], exe);
    let (mut bound, mut rebases) = (BTreeSet::new(), 0);
    for line in fixups.lines() {
        let words: Vec<&str> = line.split_whitespace().collect();
        match words.get(3) {
            Some(&"bind") => {
                bound.insert(words.last().unwrap().to_string());
            }
            Some(&"rebase") => rebases += 1,
            _ => {}
        }
    }
    let want: BTreeSet<String> = IMPORTS.iter().map(|n| format!("libSystem/_{n}")).collect();
    assert_eq!(bound, want, "{exe:?}");
    rebases
}

#[test]
fn apples_tools_agree_with_the_writer() {
    if std::env::var("GLOSS_MACHO").as_deref() != Ok("1") {
        println!("macho tools check skipped: set GLOSS_MACHO=1");
        return;
    }
    let dir = PrivateDir::new().unwrap();
    let fizzbuzz = std::fs::read_to_string("examples/fizzbuzz.gloss").unwrap();
    check(&built(dir.path(), "fizzbuzz", &fizzbuzz, &[]));
    // the writer's own pointer count is not reachable through the library, so a table
    // program, whose descriptors point into the image, only has to list some rebases
    let table = check(&built(dir.path(), "tabled", TABLE_SAVE, &["rows.csv"]));
    assert!(table > 0, "no rebases in the table program");
    let checked = gloss::check_program(TESTED).1.expect("checks");
    let bytes = checked.test_executable_for(TargetName::Arm64Macos).unwrap();
    let exe = dir.path().join("tested");
    std::fs::write(&exe, bytes).unwrap();
    check(&exe);
}
