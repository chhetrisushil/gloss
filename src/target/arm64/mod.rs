//! The arm64 target: typed instructions, their text and their encoding.

pub mod encode;
#[cfg(test)]
mod encode_flow_tests;
#[cfg(test)]
mod encode_tests;
pub mod inst;
#[cfg(test)]
mod inst_tests;
