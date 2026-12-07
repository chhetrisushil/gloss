//! A Mach-O executable for arm64 macOS: the header, five segments and the load commands.
//! Chained fixups and the code signature are added by later tasks.

const PAGE: u64 = 0x4000;
const BASE: u64 = 0x1_0000_0000;

/// Where the pieces of an image sit in memory.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Layout {
    pub code_address: u64,
    pub got_address: u64,
    pub rodata_address: u64,
    pub data_address: u64,
}

/// Everything the writer needs to lay out one executable.
pub struct Image {
    pub code: Vec<u8>,
    pub entry: usize,
    pub rodata: Vec<u8>,
    /// Offsets in `rodata` of the words that hold addresses (task 7 turns them into fixups).
    pub pointers: Vec<usize>,
    pub imports: &'static [&'static str],
    pub data_size: usize,
}

fn align_up(n: u64, align: u64) -> u64 {
    n.div_ceil(align) * align
}

/// The sizes `layout` and `write` both use.
struct Plan {
    /// The `__TEXT` segment: the header page, then the code's pages.
    text_size: u64,
    got_size: u64,
    /// The `__DATA_CONST` segment: the `__got`, then the rodata, rounded up to pages.
    const_seg_size: u64,
}

fn plan(code_len: usize, rodata_len: usize, imports: usize) -> Plan {
    let got_size = 8 * imports as u64;
    Plan {
        text_size: PAGE + align_up(code_len as u64, PAGE),
        got_size,
        const_seg_size: align_up(got_size + rodata_len as u64, PAGE),
    }
}

impl Plan {
    fn layout(&self) -> Layout {
        let got_address = BASE + self.text_size;
        Layout {
            code_address: BASE + PAGE,
            got_address,
            rodata_address: got_address + self.got_size,
            data_address: got_address + self.const_seg_size,
        }
    }
}

/// The addresses of the pieces of an image with these sizes. The zeroed data (`data_size`
/// bytes) starts a page after the read-only data and takes no room in the file.
pub fn layout(code_len: usize, rodata_len: usize, imports: usize, _data_size: usize) -> Layout {
    plan(code_len, rodata_len, imports).layout()
}

#[cfg(test)]
mod tests;
