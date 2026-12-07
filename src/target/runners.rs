//! Which machines run the executables of each target (ruling P14), as a pure function of the
//! environment and the host, shared by `tests/run_support` and the difftest's runner.

use super::TargetName;

/// The environment variable that gives the arm64 Linux runner, split on spaces.
pub const ARM64_VARIABLE: &str = "GLOSS_RUNNER_ARM64";

/// The OrbStack machines the arm64 runner and the x86-64 runner use.
pub const ARM64_MACHINE: &str = "gloss-arm64";
pub const X86_64_MACHINE: &str = "gloss-amd64";

/// A runner given as a variable's value: words split on spaces by design (a path with a space is
/// unsupported). An empty value counts as unset.
fn words(value: &str) -> Option<Vec<String>> {
    let words: Vec<String> = value
        .split(' ')
        .filter(|w| !w.is_empty())
        .map(String::from)
        .collect();
    (!words.is_empty()).then_some(words)
}

fn orb(machine: &str) -> Vec<String> {
    ["orb", "-m", machine].map(String::from).to_vec()
}

/// The runners there are, x86-64 Linux first. A command prefix that is empty runs the
/// executable directly. `has_orb` says `orb` is on the path, `orb_machines` names the machines
/// it lists (asked for only on macOS, when the arm64 runner is not given by its variable).
pub fn runners_for(
    env: &dyn Fn(&str) -> Option<String>,
    os: &str,
    arch: &str,
    has_orb: bool,
    orb_machines: &dyn Fn() -> Vec<String>,
) -> Vec<(TargetName, Vec<String>)> {
    let mut found = Vec::new();
    if let Some(r) = env("GLOSS_RUNNER") {
        // A set variable is taken as it is, even empty (to run directly).
        found.push((TargetName::X86_64Linux, words(&r).unwrap_or_default()));
    } else if os == "macos" && has_orb {
        found.push((TargetName::X86_64Linux, orb(X86_64_MACHINE)));
    } else if os == "linux" && arch == "x86_64" {
        found.push((TargetName::X86_64Linux, Vec::new()));
    }
    let arm64 = if let Some(r) = env(ARM64_VARIABLE).as_deref().and_then(words) {
        Some(r)
    } else if os == "macos" && has_orb && orb_machines().iter().any(|m| m == ARM64_MACHINE) {
        Some(orb(ARM64_MACHINE))
    } else if os == "linux" && arch == "aarch64" {
        Some(Vec::new())
    } else {
        None
    };
    found.extend(arm64.map(|r| (TargetName::Arm64Linux, r)));
    found
}

/// The line to print once for an arm64 Linux target with no runner, if it has none.
pub fn skip_lines(found: &[(TargetName, Vec<String>)]) -> Vec<String> {
    if found.iter().any(|(t, _)| *t == TargetName::Arm64Linux) {
        return Vec::new();
    }
    vec![format!(
        "run tests skipped for {}: no runner (set {ARM64_VARIABLE})",
        TargetName::Arm64Linux.display()
    )]
}

/// The machines `orb list` names, by the first word of each line; empty when `orb` fails.
pub fn orb_list_machines() -> Vec<String> {
    let Ok(list) = std::process::Command::new("orb").arg("list").output() else {
        return Vec::new();
    };
    String::from_utf8_lossy(&list.stdout)
        .lines()
        .filter_map(|l| l.split_whitespace().next().map(String::from))
        .collect()
}

/// Whether an executable called `orb` is on the path.
pub fn orb_on_path() -> bool {
    std::env::var_os("PATH")
        .is_some_and(|p| std::env::split_paths(&p).any(|d| d.join("orb").is_file()))
}

/// The text of the environment variable `name` whose value is `value`; a value that is not
/// UTF-8 is a mistake to stop on, not to ignore.
fn variable_text(name: &str, value: Option<std::ffi::OsString>) -> Option<String> {
    value.map(|v| {
        v.into_string()
            .unwrap_or_else(|v| panic!("{name} must be valid UTF-8: {v:?}"))
    })
}

/// The runners of this machine and environment, looked up once.
pub fn host_runners() -> &'static [(TargetName, Vec<String>)] {
    static FOUND: std::sync::OnceLock<Vec<(TargetName, Vec<String>)>> = std::sync::OnceLock::new();
    FOUND.get_or_init(|| {
        runners_for(
            &|name| variable_text(name, std::env::var_os(name)),
            std::env::consts::OS,
            std::env::consts::ARCH,
            orb_on_path(),
            &orb_list_machines,
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use TargetName::{Arm64Linux, X86_64Linux};

    fn found(
        vars: &[(&str, &str)],
        os: &str,
        arch: &str,
        machines: &[&str],
    ) -> Vec<(TargetName, Vec<String>)> {
        let env = |n: &str| {
            vars.iter()
                .find(|(k, _)| *k == n)
                .map(|(_, v)| v.to_string())
        };
        let machines: Vec<String> = machines.iter().map(|m| m.to_string()).collect();
        runners_for(&env, os, arch, os == "macos", &|| machines.clone())
    }

    fn strs(words: &[&str]) -> Vec<String> {
        words.iter().map(|w| w.to_string()).collect()
    }

    #[test]
    fn runners_lists_arm64_when_its_variable_is_set() {
        let got = found(&[(ARM64_VARIABLE, "true  -x")], "linux", "riscv64", &[]);
        assert_eq!(got, vec![(Arm64Linux, strs(&["true", "-x"]))]);
    }

    #[test]
    fn an_empty_arm64_variable_is_unset() {
        assert_eq!(found(&[(ARM64_VARIABLE, "")], "linux", "riscv64", &[]), []);
    }

    #[test]
    fn macos_uses_the_machines_orb_lists() {
        let both = found(&[], "macos", "aarch64", &["gloss-amd64", "gloss-arm64"]);
        assert_eq!(
            both,
            vec![
                (X86_64Linux, strs(&["orb", "-m", "gloss-amd64"])),
                (Arm64Linux, strs(&["orb", "-m", "gloss-arm64"])),
            ]
        );
        let one = found(&[], "macos", "aarch64", &["gloss-amd64"]);
        assert_eq!(one.len(), 1);
        assert_eq!(one[0].0, X86_64Linux);
    }

    #[test]
    fn linux_hosts_run_their_own_architecture_directly() {
        assert_eq!(
            found(&[], "linux", "x86_64", &[]),
            vec![(X86_64Linux, vec![])]
        );
        assert_eq!(
            found(&[], "linux", "aarch64", &[]),
            vec![(Arm64Linux, vec![])]
        );
    }

    #[test]
    fn the_variable_for_x86_64_is_taken_as_given() {
        let got = found(&[("GLOSS_RUNNER", "qemu-x86_64")], "linux", "aarch64", &[]);
        assert_eq!(got[0], (X86_64Linux, strs(&["qemu-x86_64"])));
        assert_eq!(got[1], (Arm64Linux, vec![]));
    }

    #[test]
    fn macos_without_orb_on_the_path_has_no_runner_at_all() {
        let machines = || vec!["gloss-amd64".to_string(), "gloss-arm64".to_string()];
        let none = |_: &str| None;
        assert_eq!(runners_for(&none, "macos", "aarch64", false, &machines), []);
        // a variable still gives its runner without `orb`
        let env = |n: &str| (n == ARM64_VARIABLE).then(|| "true".to_string());
        let got = runners_for(&env, "macos", "aarch64", false, &machines);
        assert_eq!(got, vec![(Arm64Linux, strs(&["true"]))]);
    }

    #[test]
    fn a_variable_text_is_the_value_and_a_missing_one_is_none() {
        let some = Some(std::ffi::OsString::from("qemu-x86_64"));
        assert_eq!(
            variable_text("GLOSS_RUNNER", some),
            Some("qemu-x86_64".into())
        );
        assert_eq!(variable_text("GLOSS_RUNNER", None), None);
    }

    #[cfg(unix)]
    #[test]
    #[should_panic(expected = r#"GLOSS_RUNNER must be valid UTF-8: "f\xFFo""#)]
    fn a_runner_variable_that_is_not_utf8_is_a_panic() {
        use std::os::unix::ffi::OsStringExt;
        let bad = std::ffi::OsString::from_vec(vec![0x66, 0xff, 0x6f]);
        variable_text("GLOSS_RUNNER", Some(bad));
    }

    #[test]
    fn the_skip_line_is_given_exactly_when_arm64_has_no_runner() {
        let none = found(&[], "linux", "riscv64", &[]);
        assert_eq!(
            skip_lines(&none),
            ["run tests skipped for arm64 Linux: no runner (set GLOSS_RUNNER_ARM64)"]
        );
        let some = found(&[(ARM64_VARIABLE, "true")], "linux", "riscv64", &[]);
        assert!(skip_lines(&some).is_empty());
    }
}
