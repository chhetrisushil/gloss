//! The real executable's argument handling: `--permissions` prints the list, nothing else does.
//! Built and run for every target with a runner.

mod run_support;

use run_support::{DEADLINE, TempDir, build_command, count_cases, each_target, run_full};

#[test]
fn the_executable_prints_its_list_only_for_exactly_permissions() {
    each_target(|target| {
        let dir = TempDir::new(&format!("permissions-run-{}", target.flag()));
        let source = dir.0.join("p.gloss");
        std::fs::write(&source, "feature start\n  show \"ran\"\n").unwrap();
        let built = build_command(&source).output().unwrap();
        assert_eq!(built.status.code(), Some(0), "{built:?}");
        let cases: [(&[&str], &[u8]); 4] = [
            (&["--permissions"], b"This program can:\n  nothing else\n"),
            (&["--permissionsX"], b"ran\n"),
            (&["--permissions", "x"], b"ran\n"),
            (&[""], b"ran\n"),
        ];
        let mut ran_cases = 0;
        for (args, want) in cases {
            let Some(ran) = run_full(&dir.0.join("p"), b"", DEADLINE, &[], None, args) else {
                return; // no runner: the build above was the check
            };
            assert_eq!(ran.unwrap(), (0, want.to_vec(), vec![]), "{args:?}");
            ran_cases += 1;
        }
        count_cases("permissions_run", target, ran_cases, cases.len());
    });
}
