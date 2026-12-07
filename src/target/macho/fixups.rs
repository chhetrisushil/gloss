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

/// A fixup at a byte offset from the start of the segment, 4-aligned.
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
        if f.at % 4 != 0 || f.at + 8 > seg_size {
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

#[cfg(test)]
#[path = "fixups_tests.rs"]
mod tests;
