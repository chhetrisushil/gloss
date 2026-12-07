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
    // Five segment commands (72 + 152 + 232 + 152 + 72 bytes) and six others (24 + 80 + 32 +
    // 24 + 24 + 56). The UUID, the fixups and the signature come in later tasks.
    assert_eq!(
        words,
        [0xfeed_facf, 0x0100_000c, 0, 2, 11, 920, 0x0020_0085, 0]
    );
}

/// A segment as (name, [vmaddr, vmsize, fileoff, filesize], [maxprot, initprot, flags]) and
/// its sections as (name, addr, size, offset, align, flags).
type Seg = (
    String,
    [u64; 4],
    [u32; 3],
    Vec<(String, u64, u64, u32, u32, u32)>,
);

fn segments(b: &[u8]) -> Vec<Seg> {
    let segs = commands(b).into_iter().filter(|&(cmd, _)| cmd == 0x19);
    segs.map(|(_, at)| {
        let nsects = u32_at(b, at + 64) as usize;
        assert_eq!(u32_at(b, at + 4) as usize, 72 + 80 * nsects);
        let sections = (0..nsects).map(|i| {
            let s = at + 72 + 80 * i;
            assert_eq!(name_at(b, s + 16), name_at(b, at + 8));
            let (a, z) = (u64_at(b, s + 32), u64_at(b, s + 40));
            let (o, n, f) = (u32_at(b, s + 48), u32_at(b, s + 52), u32_at(b, s + 64));
            (name_at(b, s), a, z, o, n, f)
        });
        let v = [24, 32, 40, 48].map(|k| u64_at(b, at + k));
        let p = [56, 60, 68].map(|k| u32_at(b, at + k));
        (name_at(b, at + 8), v, p, sections.collect())
    })
    .collect()
}

#[test]
fn the_five_segments_sit_on_16_kib_pages_as_b13_says() {
    let b = write(&image()).unwrap();
    let text = ("__text", 0x1_0000_4000, 0x48, 0x4000, 2, 0x8000_0400);
    let got = ("__got", 0x1_0000_8000, 144, 0x8000, 3, 6);
    let konst = ("__const", 0x1_0000_8090, 0x30, 0x8090, 3, 0);
    let bss = ("__bss", 0x1_0000_c000, 0x100, 0, 3, 1);
    let want = [
        ("__PAGEZERO", [0, 0x1_0000_0000, 0, 0], [0, 0, 0], vec![]),
        (
            "__TEXT",
            [0x1_0000_0000, 0x8000, 0, 0x8000],
            [5, 5, 0],
            vec![text],
        ),
        (
            "__DATA_CONST",
            [0x1_0000_8000, 0x4000, 0x8000, 0x4000],
            [3, 3, 0x10],
            vec![got, konst],
        ),
        (
            "__DATA",
            [0x1_0000_c000, 0x4000, 0, 0],
            [3, 3, 0],
            vec![bss],
        ),
        (
            "__LINKEDIT",
            [0x1_0001_0000, 0x4000, 0xc000, 0],
            [1, 1, 0],
            vec![],
        ),
    ];
    let got = segments(&b);
    assert_eq!(got.len(), 5);
    for (g, w) in got.iter().zip(want) {
        assert_eq!((g.0.as_str(), g.1, g.2), (w.0, w.1, w.2));
        let sections: Vec<_> =
            g.3.iter()
                .map(|s| (s.0.as_str(), s.1, s.2, s.3, s.4, s.5))
                .collect();
        assert_eq!(sections, w.3);
    }
    // The code at 0x4000, zeros for the got, then the rodata, up to the LINKEDIT start.
    assert_eq!(b.len(), 0xc000);
    assert_eq!(b[0x4000..0x4048], image().code[..]);
    assert!(b[0x4048..0x8090].iter().all(|&c| c == 0));
    assert_eq!(b[0x8090..0x80c0], image().rodata[..]);
    assert!(b[0x80c0..].iter().all(|&c| c == 0));
}

#[test]
fn the_other_commands_follow_the_segments_in_b13s_order() {
    let b = write(&image()).unwrap();
    let cmds = commands(&b);
    let ids: Vec<u32> = cmds.iter().map(|c| c.0).collect();
    assert_eq!(ids[5..], [0x2, 0xb, 0xe, 0x32, 0x8000_0028, 0xc]);
    let at = |i: usize| cmds[i].1;
    let cstr = |from: usize| {
        let s = b[from..].iter().take_while(|&&c| c != 0);
        String::from_utf8(s.copied().collect()).unwrap()
    };
    // LC_SYMTAB: empty tables at the start of __LINKEDIT (file offset 0xc000).
    let words =
        |from: usize, n: usize| (0..n).map(|k| u32_at(&b, from + 4 * k)).collect::<Vec<_>>();
    assert_eq!(words(at(5), 6), [2, 24, 0xc000, 0, 0xc000, 0]);
    assert_eq!(words(at(6), 20), [vec![0xb, 80], vec![0; 18]].concat());
    // LC_LOAD_DYLINKER: the name at offset 12, the command padded to 32.
    assert_eq!(words(at(7), 2), [0xe, 32]);
    assert_eq!(u32_at(&b, at(7) + 8), 12);
    assert_eq!(cstr(at(7) + 12), "/usr/lib/dyld");
    // LC_BUILD_VERSION: macOS, minos 12.0, sdk 12.0, no tools.
    assert_eq!(words(at(8), 6), [0x32, 24, 1, 0xc0000, 0xc0000, 0]);
    // LC_MAIN: entryoff 0x4000 + 0x10, stacksize 0.
    assert_eq!(words(at(9), 2), [0x8000_0028, 24]);
    assert_eq!((u64_at(&b, at(9) + 8), u64_at(&b, at(9) + 16)), (0x4010, 0));
    // LC_LOAD_DYLIB: the name at offset 24, padded to 56; timestamp 2, versions 1.0.0.
    assert_eq!(words(at(10), 6), [0xc, 56, 24, 2, 0x10000, 0x10000]);
    assert_eq!(cstr(at(10) + 24), "/usr/lib/libSystem.B.dylib");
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
