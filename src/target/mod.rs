//! Code generation targets.

pub mod arm64;
pub mod assemble;
pub mod elf;
pub(crate) mod layout;
pub mod listing;
pub mod macho;
pub mod runners;
pub mod sha256;
pub mod sign;
pub mod x86_64;

use crate::ir::Global;

/// A named address: a text or descriptor in the read-only data, a global, or a code label.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Sym {
    Text(u32),
    Desc(u32),
    Global(Global),
    Label(String),
    /// The `__got` slot of a `libSystem` function, by its name without the underscore.
    Import(&'static str),
}

/// How a listing writes a named address.
pub(crate) fn sym(s: &Sym) -> String {
    match s {
        Sym::Text(n) => format!("text_{n}"),
        Sym::Desc(n) => format!("desc_{n}"),
        Sym::Global(g) => g.name().to_string(),
        Sym::Label(l) => l.clone(),
        Sym::Import(n) => format!("got_{n}"),
    }
}

/// The targets `--target` names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TargetName {
    X86_64Linux,
    Arm64Linux,
    Arm64Macos,
}

impl TargetName {
    /// The target a `--target` flag value names.
    pub fn parse(text: &str) -> Option<TargetName> {
        [Self::X86_64Linux, Self::Arm64Linux, Self::Arm64Macos]
            .into_iter()
            .find(|n| n.flag() == text)
    }

    /// The flag value that names the target.
    pub fn flag(self) -> &'static str {
        match self {
            Self::X86_64Linux => "x86-64-linux",
            Self::Arm64Linux => "arm64-linux",
            Self::Arm64Macos => "arm64-macos",
        }
    }

    /// The name messages and listings use.
    pub fn display(self) -> &'static str {
        match self {
            Self::X86_64Linux => "x86-64 Linux",
            Self::Arm64Linux => "arm64 Linux",
            Self::Arm64Macos => "arm64 macOS",
        }
    }

    /// The target of a machine: arm64 Linux on arm64 Linux, arm64 macOS on an arm64 Mac, else
    /// x86-64 Linux.
    pub fn host_for(os: &str, arch: &str) -> TargetName {
        match (os, arch) {
            ("linux", "aarch64") => Self::Arm64Linux,
            ("macos", "aarch64") => Self::Arm64Macos,
            _ => Self::X86_64Linux,
        }
    }
}

/// A machine the compiler can produce an executable for.
pub trait Target {
    fn name(&self) -> &'static str;
    /// How an instruction writes the stack slot at `offset` from the frame pointer. Slots
    /// start at 1 (`-8`), so an offset of 0 is never asked for; it reads as `+0`.
    fn place(&self, offset: i64) -> String;
    /// How an instruction writes input `k` (1-based) of a feature with `params` inputs: the
    /// caller pushes them in order, so the last is nearest the frame pointer, and a push
    /// moves the stack by the target's stride (8 on x86-64, 16 on arm64).
    fn input_place(&self, k: usize, params: usize) -> String;
    fn executable(&self, m: &crate::ir::Module) -> Result<Vec<u8>, String>;
    fn listing(&self, m: &crate::ir::Module) -> Result<Vec<listing::Routine>, String>;
}

struct X86_64Linux;

impl Target for X86_64Linux {
    fn name(&self) -> &'static str {
        "x86-64 Linux"
    }

    fn place(&self, offset: i64) -> String {
        if offset < 0 {
            format!("[rbp-{}]", -offset)
        } else {
            format!("[rbp+{offset}]")
        }
    }

    fn input_place(&self, k: usize, params: usize) -> String {
        self.place(16 + 8 * (params - k) as i64)
    }

    fn executable(&self, m: &crate::ir::Module) -> Result<Vec<u8>, String> {
        x86_64::program::executable(m)
    }

    fn listing(&self, m: &crate::ir::Module) -> Result<Vec<listing::Routine>, String> {
        x86_64::listing::listing(&x86_64::program::assemble(m)?, m)
    }
}

pub fn x86_64_linux() -> Box<dyn Target> {
    Box::new(X86_64Linux)
}

/// How arm64 writes the stack slot at `offset` from the frame pointer (x29), on any OS.
fn arm64_place(offset: i64) -> String {
    if offset < 0 {
        format!("[x29, #-{}]", -offset)
    } else {
        format!("[x29, #{offset}]")
    }
}

/// How arm64 writes input `k` of a feature with `params` inputs (a push moves sp by 16).
fn arm64_input_place(k: usize, params: usize) -> String {
    arm64_place(16 + 16 * (params - k) as i64)
}

struct Arm64Linux;

impl Target for Arm64Linux {
    fn name(&self) -> &'static str {
        "arm64 Linux"
    }

    fn place(&self, offset: i64) -> String {
        arm64_place(offset)
    }

    fn input_place(&self, k: usize, params: usize) -> String {
        arm64_input_place(k, params)
    }

    fn executable(&self, m: &crate::ir::Module) -> Result<Vec<u8>, String> {
        arm64::program::executable(m)
    }

    fn listing(&self, m: &crate::ir::Module) -> Result<Vec<listing::Routine>, String> {
        arm64::listing::listing(&arm64::program::assemble(m)?, m)
    }
}

/// The arm64 macOS target.
struct Arm64Macos;

impl Target for Arm64Macos {
    fn name(&self) -> &'static str {
        "arm64 macOS (calls libSystem)"
    }

    fn place(&self, offset: i64) -> String {
        arm64_place(offset)
    }

    fn input_place(&self, k: usize, params: usize) -> String {
        arm64_input_place(k, params)
    }

    fn executable(&self, m: &crate::ir::Module) -> Result<Vec<u8>, String> {
        arm64::macos_program::executable(m)
    }

    fn listing(&self, m: &crate::ir::Module) -> Result<Vec<listing::Routine>, String> {
        arm64::listing::listing(&arm64::macos_program::assemble(m)?, m)
    }
}

/// The target a name stands for, or why gloss cannot build for it yet.
pub fn for_name(name: TargetName) -> Result<Box<dyn Target>, String> {
    match name {
        TargetName::X86_64Linux => Ok(x86_64_linux()),
        TargetName::Arm64Linux => Ok(Box::new(Arm64Linux)),
        TargetName::Arm64Macos => Ok(Box::new(Arm64Macos)),
    }
}

#[cfg(test)]
mod tests {
    use super::{Arm64Macos, TargetName, x86_64_linux};

    #[test]
    fn target_names_parse_and_print() {
        let all = [
            (TargetName::X86_64Linux, "x86-64-linux", "x86-64 Linux"),
            (TargetName::Arm64Linux, "arm64-linux", "arm64 Linux"),
            (TargetName::Arm64Macos, "arm64-macos", "arm64 macOS"),
        ];
        for (name, flag, display) in all {
            assert_eq!(TargetName::parse(flag), Some(name));
            assert_eq!((name.flag(), name.display()), (flag, display));
        }
        assert_eq!(TargetName::parse("arm64"), None);
        assert_eq!(TargetName::parse(""), None);
    }

    #[test]
    fn the_host_target_follows_the_machine() {
        assert_eq!(
            TargetName::host_for("linux", "aarch64"),
            TargetName::Arm64Linux
        );
        assert_eq!(
            TargetName::host_for("linux", "x86_64"),
            TargetName::X86_64Linux
        );
        assert_eq!(
            TargetName::host_for("macos", "aarch64"),
            TargetName::Arm64Macos
        );
        assert_eq!(
            TargetName::host_for("macos", "x86_64"),
            TargetName::X86_64Linux
        );
    }

    #[test]
    fn places_are_written_as_the_target_writes_them() {
        assert_eq!(x86_64_linux().place(-8), "[rbp-8]");
        assert_eq!(x86_64_linux().place(16), "[rbp+16]");
        assert_eq!(x86_64_linux().place(0), "[rbp+0]");
        let arm = super::for_name(TargetName::Arm64Linux).unwrap();
        assert_eq!(arm.place(-8), "[x29, #-8]");
        assert_eq!(arm.place(16), "[x29, #16]");
    }

    #[test]
    fn inputs_are_placed_by_the_targets_push_stride() {
        let x86 = x86_64_linux();
        let places =
            |t: &dyn super::Target| (1..=3).map(|k| t.input_place(k, 3)).collect::<Vec<_>>();
        assert_eq!(places(&*x86), ["[rbp+32]", "[rbp+24]", "[rbp+16]"]);
        let arm = super::for_name(TargetName::Arm64Linux).unwrap();
        assert_eq!(places(&*arm), ["[x29, #48]", "[x29, #32]", "[x29, #16]"]);
    }

    #[test]
    fn every_target_builds() {
        for n in [
            TargetName::X86_64Linux,
            TargetName::Arm64Linux,
            TargetName::Arm64Macos,
        ] {
            assert!(super::for_name(n).is_ok(), "{n:?}");
        }
    }

    #[test]
    fn the_arm64_macos_target_is_named_and_places_as_arm64_linux() {
        use super::Target;
        let mac = Arm64Macos;
        assert_eq!(mac.name(), "arm64 macOS (calls libSystem)");
        let places = |t: &dyn Target| {
            (
                t.place(-8),
                t.place(16),
                (1..=3).map(|k| t.input_place(k, 3)).collect::<Vec<_>>(),
            )
        };
        assert_eq!(
            places(&mac),
            places(&*super::for_name(TargetName::Arm64Linux).unwrap())
        );
        assert_eq!(mac.input_place(1, 3), "[x29, #48]");
        let (_, checked) = crate::check_program("feature start\n  show 1\n");
        let c = checked.unwrap();
        let module = crate::lower::lower(c.program(), &c.types, c.src()).unwrap();
        let bytes = mac.executable(&module).unwrap();
        assert_eq!(&bytes[..4], &0xfeed_facf_u32.to_le_bytes());
        let routines = mac.listing(&module).unwrap();
        assert!(routines.iter().any(|r| r.name == "arm64.path_escapes"));
    }

    #[test]
    fn the_x86_64_linux_target_is_named() {
        assert_eq!(x86_64_linux().name(), "x86-64 Linux");
    }
}
