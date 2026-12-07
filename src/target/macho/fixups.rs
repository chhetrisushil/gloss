//! The chained fixups of one segment: dyld binds the `__got` slots to libSystem and rebases
//! the addresses in the read-only data, following chains that start in each page, as ld
//! writes them (format 6 pointers, imports format 1, 16 KiB pages).

const PAGE: u64 = 0x4000;
/// `DYLD_CHAINED_PTR_START_NONE`: a page with no fixup.
const START_NONE: u16 = 0xffff;
const TARGET_BITS: u32 = 36;
const ORDINAL_BITS: u32 = 24;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FixupKind {
    /// The word is an address: the offset of its target from `__TEXT`'s vmaddr.
    Rebase(u64),
    /// The word is the address of the import with this index.
    Bind(u32),
}

/// A fixup at a byte offset from the start of the segment, 8-aligned (a pointer never straddles pages).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fixup {
    pub at: u64,
    pub kind: FixupKind,
}

/// The chains of a segment: where each page's chain starts, and the words that go in the
/// segment in place of the data.
#[derive(Debug, PartialEq, Eq)]
pub struct Chains {
    /// Per page, the offset of its first fixup, or `0xffff`.
    pub starts: Vec<u16>,
    /// (offset from the segment start, the chained pointer word), in address order.
    pub words: Vec<(u64, u64)>,
}

/// Chains the fixups of a segment of `seg_size` bytes. The fixups must be in address order and
/// every bind ordinal an index below `imports`. A chain never leaves its page, and `next`
/// counts 4-byte strides.
pub fn chains(fixups: &[Fixup], imports: usize, seg_size: u64) -> Result<Chains, String> {
    for f in fixups {
        if f.at % 8 != 0 || f.at + 8 > seg_size {
            return Err(format!("a fixup at {:#x} is misplaced", f.at));
        }
    }
    for pair in fixups.windows(2) {
        if pair[0].at + 8 > pair[1].at {
            return Err(format!(
                "the fixup at {:#x} overlaps or is out of order",
                pair[1].at
            ));
        }
    }
    let mut starts = vec![START_NONE; seg_size.div_ceil(PAGE) as usize];
    let mut words = vec![];
    for (i, f) in fixups.iter().enumerate() {
        let page = f.at / PAGE;
        let next_in_page = fixups.get(i + 1).filter(|n| n.at / PAGE == page);
        let next = next_in_page.map_or(0, |n| (n.at - f.at) / 4);
        if starts[page as usize] == START_NONE {
            starts[page as usize] = (f.at % PAGE) as u16;
        }
        let word = match f.kind {
            FixupKind::Rebase(target) if target >> TARGET_BITS == 0 => target,
            FixupKind::Bind(ord) if (ord as usize) < imports && ord >> ORDINAL_BITS == 0 => {
                u64::from(ord) | 1 << 63
            }
            _ => return Err(format!("the fixup at {:#x} has no valid target", f.at)),
        };
        words.push((f.at, word | next << 51));
    }
    Ok(Chains { starts, words })
}

const PTR_64_OFFSET: u16 = 6;
const IMPORT_FORMAT: u32 = 1;
const HEADER_SIZE: usize = 32;

/// The blob of `LC_DYLD_CHAINED_FIXUPS` for `__LINKEDIT`, padded to 8: the header, the
/// starts of segment `seg_index` (memory offset `seg_offset` from the image) of `seg_count`, the imports and
/// their names. Every other segment's start offset is 0, as ld writes.
pub fn encode(
    chains: &Chains,
    seg_count: usize,
    seg_index: usize,
    seg_offset: u64,
    imports: &[&str],
) -> Vec<u8> {
    // The symbols start with an empty name, as ld writes them. An import is library
    // ordinal 1 (libSystem), not weak, and the offset of its name.
    let mut symbols = vec![0u8];
    let mut import_words = vec![];
    for name in imports {
        import_words.push(1 | (symbols.len() as u32) << 9);
        symbols.extend_from_slice(name.as_bytes());
        symbols.push(0);
    }
    // `dyld_chained_starts_in_image` (the count, an offset per segment), then the one
    // `dyld_chained_starts_in_segment` (22 bytes and a `u16` per page).
    let image_size = 4 + 4 * seg_count;
    let seg_size = 22 + 2 * chains.starts.len();
    let imports_offset = HEADER_SIZE + image_size + seg_size.next_multiple_of(4);
    let symbols_offset = imports_offset + 4 * imports.len();
    let mut b = vec![];
    let header = [0, HEADER_SIZE, imports_offset, symbols_offset];
    let header = header.map(|v| v as u32);
    for v in header
        .into_iter()
        .chain([imports.len() as u32, IMPORT_FORMAT, 0])
    {
        b.extend_from_slice(&v.to_le_bytes());
    }
    b.resize(HEADER_SIZE, 0);
    b.extend_from_slice(&(seg_count as u32).to_le_bytes());
    for i in 0..seg_count {
        let offset = if i == seg_index { image_size } else { 0 };
        b.extend_from_slice(&(offset as u32).to_le_bytes());
    }
    b.extend_from_slice(&(seg_size as u32).to_le_bytes());
    b.extend_from_slice(&(PAGE as u16).to_le_bytes());
    b.extend_from_slice(&PTR_64_OFFSET.to_le_bytes());
    b.extend_from_slice(&seg_offset.to_le_bytes());
    b.extend_from_slice(&0u32.to_le_bytes()); // max_valid_pointer
    b.extend_from_slice(&(chains.starts.len() as u16).to_le_bytes());
    for s in &chains.starts {
        b.extend_from_slice(&s.to_le_bytes());
    }
    b.resize(imports_offset, 0);
    for w in import_words {
        b.extend_from_slice(&w.to_le_bytes());
    }
    b.extend(symbols);
    b.resize(b.len().next_multiple_of(8), 0);
    b
}

#[cfg(test)]
#[path = "fixups_tests.rs"]
mod tests;
