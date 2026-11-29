//! The simulated address space: sparse little-endian bytes, with the read-only texts,
//! descriptors and globals laid out at fixed addresses. Unwritten bytes read as zero.

use crate::ir::{
    COPY_WORK_BYTES, Data, EQUAL_WORK_BYTES, FREE_LARGE_BYTES, FREE_LISTS_BYTES, Global,
    IO_BUF_BYTES, JSON_WORK_BYTES, Module, NUMBER_BUF_BYTES, RELEASE_WORK_BYTES, SHOW_WORK_BYTES,
    TEST_STATE_BYTES, TRACE_STATE_BYTES, rodata,
};
use std::collections::HashMap;

/// Where read-only texts start: each is an 8-byte header (count `IMMORTAL`, size 0), an
/// 8-byte little-endian length, then the bytes, padded to 8-byte alignment. A text's address
/// is its length's, so the first text is at `TEXT_BASE + 8`.
const TEXT_BASE: u64 = 0x1000_0000;
/// Where `Prim::Map` hands out memory.
const MAP_BASE: u64 = 0x4000_0000_0000;
/// The most one `Prim::Map` call may ask for.
const MAP_LIMIT: i64 = 1 << 40;
/// Where the globals start, in the order of `GLOBALS`.
const GLOBAL_BASE: u64 = 0x2000_0000;

/// The globals in the order they are laid out, the same as the executable's.
pub(crate) const GLOBALS: [Global; 20] = [
    Global::HeapNext,
    Global::HeapEnd,
    Global::StackLimit,
    Global::OutLen,
    Global::OutBuf,
    Global::InLen,
    Global::InPos,
    Global::InBuf,
    Global::EntrySp,
    Global::Tables,
    Global::NumBuf,
    Global::TestState,
    Global::TraceState,
    Global::CopyWork,
    Global::EqualWork,
    Global::ShowWork,
    Global::JsonWork,
    Global::FreeLists,
    Global::FreeLarge,
    Global::ReleaseWork,
];

fn global_size(g: Global) -> u64 {
    match g {
        Global::NumBuf => NUMBER_BUF_BYTES as u64,
        Global::TestState => TEST_STATE_BYTES as u64,
        Global::TraceState => TRACE_STATE_BYTES as u64,
        Global::CopyWork => COPY_WORK_BYTES as u64,
        Global::EqualWork => EQUAL_WORK_BYTES as u64,
        Global::ShowWork => SHOW_WORK_BYTES as u64,
        Global::JsonWork => JSON_WORK_BYTES as u64,
        Global::FreeLists => FREE_LISTS_BYTES as u64,
        Global::FreeLarge => FREE_LARGE_BYTES as u64,
        Global::ReleaseWork => RELEASE_WORK_BYTES as u64,
        Global::OutBuf | Global::InBuf => IO_BUF_BYTES as u64,
        Global::HeapNext
        | Global::HeapEnd
        | Global::StackLimit
        | Global::EntrySp
        | Global::Tables
        | Global::OutLen
        | Global::InLen
        | Global::InPos => 8,
    }
}

fn global_address(g: Global) -> u64 {
    let before = GLOBALS.iter().take_while(|&&other| other != g);
    GLOBAL_BASE + before.map(|&other| global_size(other)).sum::<u64>()
}

#[derive(Clone)]
pub struct Memory {
    bytes: HashMap<u64, u8>,
    text_addrs: Vec<u64>,
    desc_addrs: Vec<u64>,
    /// The end of the read-only texts and descriptors.
    rodata_end: u64,
    /// The blocks `Prim::Map` handed out, as start and end addresses.
    mapped: Vec<(u64, u64)>,
}

impl Memory {
    /// An address space holding `module`'s texts and descriptors.
    pub fn new(module: &Module) -> Memory {
        let mut memory = Memory {
            bytes: HashMap::new(),
            text_addrs: Vec::new(),
            desc_addrs: Vec::new(),
            rodata_end: TEXT_BASE,
            mapped: Vec::new(),
        };
        let laid = rodata(module, TEXT_BASE);
        for (i, byte) in laid.bytes.iter().enumerate() {
            memory.write_byte(TEXT_BASE + i as u64, *byte);
        }
        memory.text_addrs = laid.texts.iter().map(|o| TEXT_BASE + *o as u64).collect();
        memory.desc_addrs = laid.descs.iter().map(|o| TEXT_BASE + *o as u64).collect();
        memory.rodata_end = TEXT_BASE + laid.bytes.len() as u64;
        memory
    }

    /// Whether `addr` is in the mapped blocks `alloc` takes from, not the read-only data.
    pub fn is_heap(&self, addr: u64) -> bool {
        self.mapped
            .iter()
            .any(|&(start, end)| (start..end).contains(&addr))
    }

    pub fn address_of(&self, data: Data) -> u64 {
        match data {
            Data::Text(i) => self.text_addrs[i as usize],
            Data::Desc(i) => self.desc_addrs[i as usize],
            Data::Global(g) => global_address(g),
        }
    }

    /// Hands out `len` fresh zeroed bytes, or gives 0 when `len` is not from 1 byte to 1 TiB, as mmap fails on 0.
    /// The 1 TiB cap is irsim's own: Linux may overcommit and grant more (or refuse less).
    /// Unwritten bytes read as zero, so the block needs no filling.
    pub fn map(&mut self, len: i64) -> u64 {
        if !(1..=MAP_LIMIT).contains(&len) {
            return 0;
        }
        let start = self.mapped.last().map_or(MAP_BASE, |&(_, end)| end);
        self.mapped
            .push((start, start + (len as u64).next_multiple_of(8)));
        start
    }

    /// Whether the `len` bytes at `addr` lie in the read-only data, or (when `write` is set,
    /// only there) in the globals or a mapped block. The stack is the machine's to check.
    pub fn allows(&self, addr: u64, len: u64, write: bool) -> bool {
        let Some(end) = addr.checked_add(len) else {
            return false;
        };
        let globals_end = GLOBAL_BASE + GLOBALS.iter().map(|&g| global_size(g)).sum::<u64>();
        let in_rodata = addr >= TEXT_BASE && end <= self.rodata_end;
        let in_globals = addr >= GLOBAL_BASE && end <= globals_end;
        let in_mapped = self.mapped.iter().any(|&(s, e)| addr >= s && end <= e);
        in_globals || in_mapped || (in_rodata && !write)
    }

    pub fn read_byte(&self, addr: u64) -> u8 {
        self.bytes.get(&addr).copied().unwrap_or(0)
    }

    pub fn write_byte(&mut self, addr: u64, value: u8) {
        self.bytes.insert(addr, value);
    }

    pub fn read(&self, addr: u64) -> i64 {
        let mut bytes = [0u8; 8];
        for (i, byte) in bytes.iter_mut().enumerate() {
            *byte = self.read_byte(addr.wrapping_add(i as u64));
        }
        i64::from_le_bytes(bytes)
    }

    pub fn write(&mut self, addr: u64, value: i64) {
        for (i, byte) in value.to_le_bytes().into_iter().enumerate() {
            self.write_byte(addr.wrapping_add(i as u64), byte);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_globals_are_laid_out_alike_in_irsim_and_the_executable() {
        use crate::target::x86_64::program as exe;
        assert_eq!(GLOBALS, exe::GLOBALS);
        for g in GLOBALS {
            assert_eq!(global_size(g), exe::global_size(g) as u64, "{g:?}");
        }
    }

    #[test]
    fn test_state_is_2048_bytes_in_both_layouts() {
        use crate::target::x86_64::program as exe;
        assert_eq!(global_size(Global::TestState), 2048);
        assert_eq!(exe::global_size(Global::TestState), 2048);
        assert_eq!(crate::ir::TEST_STATE_BYTES, 2048);
    }

    #[test]
    fn trace_state_is_32_bytes_in_both_layouts() {
        use crate::target::x86_64::program as exe;
        assert_eq!(global_size(Global::TraceState), 32);
        assert_eq!(exe::global_size(Global::TraceState), 32);
        assert_eq!(crate::ir::TRACE_STATE_BYTES, 32);
    }

    #[test]
    fn the_older_globals_keep_their_m4_addresses() {
        // 8 words, two 4096-byte buffers and the 32-byte number buffer come before the test
        // state; the trace state goes after it, so nothing earlier moves.
        let before_test_state = GLOBAL_BASE + 8 * 8 + 2 * 4096 + 32;
        assert_eq!(global_address(Global::TestState), before_test_state);
        assert_eq!(global_address(Global::TraceState), before_test_state + 2048);
        assert_eq!(global_address(Global::HeapNext), GLOBAL_BASE);
    }

    #[test]
    fn the_free_list_and_release_globals_come_last_in_both_layouts() {
        use crate::target::x86_64::program as exe;
        assert_eq!(
            GLOBALS[17..],
            [Global::FreeLists, Global::FreeLarge, Global::ReleaseWork]
        );
        assert_eq!(global_size(Global::FreeLists), 72);
        assert_eq!(global_size(Global::FreeLarge), 8);
        assert_eq!(exe::global_size(Global::FreeLists), 72);
        assert_eq!(exe::global_size(Global::FreeLarge), 8);
        assert_eq!(global_size(Global::ReleaseWork), 8);
        assert_eq!(exe::global_size(Global::ReleaseWork), 8);
        assert_eq!(
            global_address(Global::ReleaseWork),
            global_address(Global::FreeLarge) + 8
        );
        assert_eq!(
            global_address(Global::FreeLarge),
            global_address(Global::FreeLists) + 72
        );
    }

    #[test]
    fn words_are_little_endian_and_unwritten_bytes_are_zero() {
        let mut memory = Memory::new(&Module::default());
        assert_eq!(memory.read(0x5000), 0);
        memory.write(0x5000, 0x0102_0304_0506_0708);
        assert_eq!(memory.read_byte(0x5000), 0x08);
        assert_eq!(memory.read_byte(0x5007), 0x01);
        assert_eq!(memory.read(0x5000), 0x0102_0304_0506_0708);
    }

    #[test]
    fn texts_are_a_length_then_bytes_each_8_byte_aligned() {
        let mut m = Module::default();
        let first = m.text(b"hello");
        let second = m.text(b"");
        let memory = Memory::new(&m);
        let at = memory.address_of(Data::Text(first));
        assert_eq!(at, 0x1000_0008);
        assert_eq!(memory.read(at), 5);
        assert_eq!(memory.read_byte(at + 8), b'h');
        assert_eq!(memory.read_byte(at + 12), b'o');
        assert_eq!(memory.address_of(Data::Text(second)), 0x1000_0020);
    }

    #[test]
    fn descriptors_follow_the_texts() {
        let mut m = Module::default();
        m.text(b"abc");
        let number = m.desc(crate::ir::Desc::Number);
        let text = m.desc(crate::ir::Desc::Text);
        let memory = Memory::new(&m);
        assert_eq!(memory.address_of(Data::Desc(number)), 0x1000_0018);
        assert_eq!(memory.address_of(Data::Desc(text)), 0x1000_0020);
    }

    #[test]
    fn globals_follow_declaration_order() {
        let memory = Memory::new(&Module::default());
        let at = |g| memory.address_of(Data::Global(g));
        assert_eq!(at(Global::HeapNext), 0x2000_0000);
        assert_eq!(at(Global::StackLimit), 0x2000_0010);
        assert_eq!(at(Global::OutBuf), 0x2000_0020);
        assert_eq!(at(Global::InLen), 0x2000_0020 + 4096);
        assert_eq!(at(Global::InBuf), 0x2000_0020 + 4096 + 16);
    }
}
