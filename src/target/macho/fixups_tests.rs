use super::*;

fn u64_at(b: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(b[at..at + 8].try_into().unwrap())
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
