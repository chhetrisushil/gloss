use super::*;

// A fixed input: 0x48 bytes of code (entry at 0x10), 0x30 bytes of rodata, 18 imports and
// a data size of 0x100. Every expected value is written out by hand from B13.
const IMPORTS: [&str; 18] = ["x"; 18];

fn image() -> Image {
    Image {
        code: (0..0x48).map(|i| i as u8).collect(),
        entry: 0x10,
        rodata: (0..0x30).map(|i| 0x80 + i as u8).collect(),
        pointers: vec![],
        imports: &IMPORTS,
        data_size: 0x100,
    }
}

fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(b[at..at + 4].try_into().unwrap())
}

fn u64_at(b: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(b[at..at + 8].try_into().unwrap())
}

fn name_at(b: &[u8], at: usize) -> String {
    let n = b[at..at + 16].iter().take_while(|&&c| c != 0);
    String::from_utf8(n.copied().collect()).unwrap()
}

/// The load commands of an image: (cmd, offset of the command in the file).
fn commands(b: &[u8]) -> Vec<(u32, usize)> {
    let mut at = 32;
    let mut out = vec![];
    for _ in 0..u32_at(b, 16) {
        out.push((u32_at(b, at), at));
        at += u32_at(b, at + 4) as usize;
    }
    assert_eq!(at, 32 + u32_at(b, 20) as usize);
    out
}

#[test]
fn the_header_is_a_pie_arm64_executable() {
    let b = write(&image()).unwrap();
    let words: Vec<u32> = (0..8).map(|i| u32_at(&b, 4 * i)).collect();
    // One command, the 72-byte PAGEZERO segment (the others come later).
    assert_eq!(
        words,
        [0xfeed_facf, 0x0100_000c, 0, 2, 1, 72, 0x0020_0085, 0]
    );
    assert_eq!(b.len(), 0x4000);
}

#[test]
fn the_page_zero_segment_maps_the_first_4_gib_with_no_access() {
    let b = write(&image()).unwrap();
    let cmds = commands(&b);
    assert_eq!(cmds, [(0x19, 32)]);
    let at = cmds[0].1;
    assert_eq!(name_at(&b, at + 8), "__PAGEZERO");
    let nums = [24, 32, 40, 48].map(|k| u64_at(&b, at + k));
    assert_eq!(nums, [0, 0x1_0000_0000, 0, 0]);
    // maxprot, initprot, nsects, flags
    assert_eq!([56, 60, 64, 68].map(|k| u32_at(&b, at + k)), [0; 4]);
}

#[test]
fn an_entry_outside_the_code_is_refused() {
    let img = Image {
        entry: 0x48,
        ..image()
    };
    assert!(write(&img).is_err());
}

#[test]
fn layout_puts_each_piece_on_the_page_after_the_last() {
    // 0x48 bytes of code, 0x30 of rodata, 18 imports, 0x100 of data: B13 by hand.
    let l = layout(0x48, 0x30, 18, 0x100);
    assert_eq!(l.code_address, 0x1_0000_4000);
    assert_eq!(l.got_address, 0x1_0000_8000);
    assert_eq!(l.rodata_address, 0x1_0000_8090);
    assert_eq!(l.data_address, 0x1_0000_c000);
    // A larger code and rodata move everything after them.
    let l = layout(0x4001, 0x4000, 18, 0x4001);
    assert_eq!(l.got_address, 0x1_0000_c000);
    assert_eq!(l.rodata_address, 0x1_0000_c090);
    assert_eq!(l.data_address, 0x1_0001_4000);
}
