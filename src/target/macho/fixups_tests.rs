use super::*;

fn u64_at(b: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(b[at..at + 8].try_into().unwrap())
}

fn u16_at(b: &[u8], at: usize) -> u16 {
    u16::from_le_bytes(b[at..at + 2].try_into().unwrap())
}

fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(b[at..at + 4].try_into().unwrap())
}

fn bind(at: u64, ordinal: u32) -> Fixup {
    Fixup {
        at,
        kind: FixupKind::Bind(ordinal),
    }
}

fn rebase(at: u64, target: u64) -> Fixup {
    Fixup {
        at,
        kind: FixupKind::Rebase(target),
    }
}

/// An independent reader: the words placed on zeroed segment bytes, then each page's chain
/// followed from its start, `next` in 4-byte strides, as (offset, "bind N" or "rebase T").
fn walk(c: &Chains, imports: u64, size: usize) -> Vec<(u64, String)> {
    let mut seg = vec![0; size];
    for &(at, w) in &c.words {
        seg[at as usize..at as usize + 8].copy_from_slice(&w.to_le_bytes());
    }
    let mut out = vec![];
    for (page, &start) in c.starts.iter().enumerate() {
        if start == 0xffff {
            continue;
        }
        let mut at = page * 0x4000 + start as usize;
        loop {
            let w = u64_at(&seg, at);
            let next = (w >> 51 & 0xfff) as usize;
            if w >> 63 == 1 {
                // ordinal:24, addend:8, reserved:19, next:12, bind:1
                assert_eq!(w >> 24 & 0xff, 0, "addend");
                assert_eq!(w >> 32 & 0x7ffff, 0, "reserved");
                assert!(w & 0xff_ffff < imports, "ordinal in range");
                out.push((at as u64, format!("bind {}", w & 0xff_ffff)));
            } else {
                // target:36, high8:8, reserved:7, next:12, bind:1
                assert_eq!(w >> 36 & 0x7fff, 0, "high8 and reserved");
                out.push((at as u64, format!("rebase {:#x}", w & 0xf_ffff_ffff)));
            }
            if next == 0 {
                break;
            }
            at += next * 4;
        }
    }
    out
}

fn run(fixups: &[Fixup], size: u64) -> (Chains, Vec<(u64, String)>) {
    let c = chains(fixups, 3, size).unwrap();
    let seen = walk(&c, 3, size as usize);
    (c, seen)
}

#[test]
fn every_bind_and_rebase_decodes_back_from_the_chains() {
    let fixups = [
        bind(0, 0),
        bind(8, 1),
        bind(16, 2),
        rebase(0x18, 0x8_0000),
        rebase(0x20, 0x4010),
        rebase(0x38, 0xf_ffff_ffff),
    ];
    let (c, seen) = run(&fixups, 0x4000);
    assert_eq!(c.starts, [0]);
    let want = [
        (0, "bind 0"),
        (8, "bind 1"),
        (16, "bind 2"),
        (0x18, "rebase 0x80000"),
        (0x20, "rebase 0x4010"),
        (0x38, "rebase 0xfffffffff"),
    ];
    assert_eq!(seen, want.map(|(a, s)| (a, s.to_string())));
}

#[test]
fn next_counts_four_byte_strides_and_the_last_is_zero() {
    let (c, _) = run(&[bind(0, 0), bind(8, 1), rebase(0x18, 0x4000)], 0x4000);
    let nexts: Vec<u64> = c.words.iter().map(|w| w.1 >> 51 & 0xfff).collect();
    assert_eq!(nexts, [2, 4, 0]);
}

#[test]
fn a_page_without_fixups_starts_at_ffff() {
    // Pages 0 and 2 have fixups; pages 1 and 3 have none.
    let fixups = [
        bind(0x10, 0),
        rebase(0x8008, 0x4000),
        rebase(0x8010, 0x4008),
    ];
    let (c, seen) = run(&fixups, 0x1_0000);
    assert_eq!(c.starts, [0x10, 0xffff, 8, 0xffff]);
    assert_eq!(seen.len(), 3);
    assert_eq!(seen[1].0, 0x8008);
}

#[test]
fn rodata_that_crosses_a_page_has_two_chain_starts() {
    let fixups = [
        bind(0, 0),
        rebase(0x3ff0, 0x4000),
        rebase(0x3ff8, 0x4008),
        rebase(0x4000, 0x4010),
        rebase(0x4010, 0x4018),
    ];
    let (c, seen) = run(&fixups, 0x8000);
    assert_eq!(c.starts, [0, 0]);
    assert_eq!(seen.len(), 5);
    // The last fixup of page 0 ends its chain, so the walk does not cross.
    assert_eq!(c.words[2].1 >> 51 & 0xfff, 0);
    assert_eq!(c.words[3].1 >> 51 & 0xfff, 4);
}

#[test]
fn misplaced_fixups_are_refused() {
    let one = |f: Fixup| chains(&[f], 3, 0x4000);
    assert!(one(bind(2, 0)).is_err(), "unaligned");
    assert!(one(bind(4, 0)).is_err(), "not 8-aligned");
    assert!(one(bind(0x3ffc, 0)).is_err(), "past the end");
    assert!(one(bind(0, 3)).is_err(), "no such import");
    assert!(one(rebase(0, 1 << 36)).is_err(), "target too wide");
    let both = |a: Fixup, b: Fixup| chains(&[a, b], 3, 0x4000);
    assert!(both(bind(8, 0), bind(0, 1)).is_err(), "out of order");
    assert!(both(bind(0, 0), bind(0, 1)).is_err(), "same place");
}

#[test]
fn the_blob_has_ld_s_header_starts_imports_and_nul_separated_names() {
    let c = chains(&[bind(0, 0), rebase(0x4008, 0x4000)], 3, 0x8000).unwrap();
    let b = encode(&c, 5, 2, 0x8000, &["_write", "_exit", "_mmap"]);
    assert_eq!(b.len() % 8, 0);
    // version 0, starts at 0x20, imports 3 (format 1), symbols format 0.
    let (starts, imports, symbols) = (u32_at(&b, 4), u32_at(&b, 8), u32_at(&b, 12));
    assert_eq!((u32_at(&b, 0), starts, u32_at(&b, 16)), (0, 0x20, 3));
    assert_eq!((u32_at(&b, 20), u32_at(&b, 24)), (1, 0));
    // seg_count 5; only __DATA_CONST has a start record (offset 24, after the image's 24).
    let starts = starts as usize;
    let offsets: Vec<u32> = (0..6).map(|i| u32_at(&b, starts + 4 * i)).collect();
    assert_eq!(offsets, [5, 0, 0, 24, 0, 0]);
    // size 26 (22 + 2 pages, unpadded, as ld), page size 0x4000, format 6, the offset, 2 pages.
    let s = starts + 24;
    assert_eq!(u32_at(&b, s), 26);
    assert_eq!((u16_at(&b, s + 4), u16_at(&b, s + 6)), (0x4000, 6));
    assert_eq!(u32_at(&b, s + 8), 0x8000);
    assert_eq!((u16_at(&b, s + 20), u16_at(&b, s + 22)), (2, 0));
    assert_eq!(u16_at(&b, s + 24), 8);
    assert_eq!(imports as usize, s + 28);
    assert_eq!(symbols, imports + 12);
    let symbols = symbols as usize;
    assert_eq!(&b[symbols..symbols + 20], b"\0_write\0_exit\0_mmap\0");
    // Each import: library ordinal 1, not weak, the offset of its name in the symbols.
    let words: Vec<u32> = (0..3)
        .map(|i| u32_at(&b, imports as usize + 4 * i))
        .collect();
    assert_eq!(words, [1 | 1 << 9, 1 | 8 << 9, 1 | 14 << 9]);
}
