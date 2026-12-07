//! The arm64 target: typed instructions, their text and their encoding.

/// The operating system an arm64 program is lowered for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Os {
    Linux,
    Macos,
}

pub mod arith;
#[cfg(test)]
mod arith_model;
#[cfg(test)]
mod arith_model_tests;
#[cfg(test)]
mod arith_tests;
pub mod encode;
#[cfg(test)]
mod encode_flow_tests;
#[cfg(test)]
mod encode_tests;
pub mod inst;
#[cfg(test)]
mod inst_tests;
pub mod linux;
#[cfg(test)]
mod linux_tests;
pub mod listing;
#[cfg(test)]
mod listing_tests;
pub mod lower;
#[cfg(test)]
mod lower_tests;
pub mod macos;
#[cfg(test)]
mod macos_entry_tests;
#[cfg(test)]
mod macos_file_tests;
pub mod macos_path;
#[cfg(test)]
mod macos_process_tests;
pub mod macos_program;
#[cfg(test)]
mod macos_program_tests;
#[cfg(test)]
mod macos_tests;
pub mod program;
mod relax;
#[cfg(test)]
mod tests;
