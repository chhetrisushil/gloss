//! Opt-in (`GLOSS_OBJDUMP=1`): every arm64 instruction the encoder can make is disassembled
//! by GNU objdump in the arm64 machine and compared with our own text.

#[path = "objdump_arm64/cmp.rs"]
mod cmp;
