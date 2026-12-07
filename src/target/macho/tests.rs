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
fn import_names_get_the_leading_underscore_dyld_looks_up() {
    const NAMES: [&str; 2] = ["write", "_exit"];
    let img = Image {
        imports: &NAMES,
        ..image()
    };
    let b = write(&img).unwrap();
    let has = |needle: &[u8]| b.windows(needle.len()).any(|w| w == needle);
    assert!(has(b"\0_write\0__exit\0"), "C names are _write and __exit");
}

#[test]
fn the_header_is_a_pie_arm64_executable() {
    let b = write(&image()).unwrap();
    let words: Vec<u32> = (0..8).map(|i| u32_at(&b, 4 * i)).collect();
    // Five segment commands (72 + 152 + 232 + 152 + 72 bytes) and eight others (16 + 24 + 80 +
    // 32 + 24 + 24 + 24 + 56). The signature command comes in task 8, which updates these.
    assert_eq!(
        words,
        [0xfeed_facf, 0x0100_000c, 0, 2, 14, 976, 0x0020_0085, 0]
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
            // reloff, nreloc, reserved1, reserved2, reserved3
            assert_eq!([56, 60, 68, 72, 76].map(|k| u32_at(b, s + k)), [0; 5]);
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
    // Flags 0 (S_REGULAR): dyld refuses type 6 without an indirect symbol table.
    let got = ("__got", 0x1_0000_8000, 144, 0x8000, 3, 0);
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
            [0x1_0001_0000, 0x4000, 0xc000, LINKEDIT],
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
    // The code at 0x4000, then the got's bind words (the last bind ends its chain), the
    // rodata, and the fixups blob at the LINKEDIT start.
    assert_eq!(b.len(), 0xc000 + LINKEDIT as usize);
    assert_eq!(b[0x4000..0x4048], image().code[..]);
    assert!(b[0x4048..0x8000].iter().all(|&c| c == 0));
    for i in 0..18u64 {
        let next = if i == 17 { 0 } else { 2 };
        assert_eq!(
            u64_at(&b, 0x8000 + 8 * i as usize),
            1 << 63 | next << 51 | i
        );
    }
    assert_eq!(b[0x8090..0x80c0], image().rodata[..]);
    assert!(b[0x80c0..0xc000].iter().all(|&c| c == 0));
}

/// The size of the fixups blob of `image()`: a 32-byte header, 24 bytes of image starts, 24 of
/// segment starts (one page), 18 imports of 4 bytes, the symbols (1 + 18 * 3 bytes: `_x` and a
/// NUL each), padded.
const BLOB: u64 = 208;

/// `__LINKEDIT`'s file size: the blob (already 16-aligned), then the signature of the 13 pages
/// before it: 20 + 88 + 14 + 13 * 32 = 538 bytes, padded to 544.
const LINKEDIT: u64 = BLOB + 544;

#[test]
fn the_other_commands_follow_the_segments_in_b13s_order() {
    let b = write(&image()).unwrap();
    let cmds = commands(&b);
    let ids: Vec<u32> = cmds.iter().map(|c| c.0).collect();
    // The signature is last, as ld places it.
    let want = [
        0x8000_0034,
        0x2,
        0xb,
        0xe,
        0x1b,
        0x32,
        0x8000_0028,
        0xc,
        0x1d,
    ];
    assert_eq!(ids[5..], want);
    let at = |i: usize| cmds[i].1;
    let cstr = |from: usize| {
        let s = b[from..].iter().take_while(|&&c| c != 0);
        String::from_utf8(s.copied().collect()).unwrap()
    };
    let words =
        |from: usize, n: usize| (0..n).map(|k| u32_at(&b, from + 4 * k)).collect::<Vec<_>>();
    // LC_DYLD_CHAINED_FIXUPS: the blob at the start of __LINKEDIT (file offset 0xc000).
    assert_eq!(words(at(5), 4), [0x8000_0034, 16, 0xc000, BLOB as u32]);
    // LC_SYMTAB: empty tables after the blob.
    let after = 0xc000 + BLOB as u32;
    assert_eq!(words(at(6), 6), [2, 24, after, 0, after, 0]);
    assert_eq!(words(at(7), 20), [vec![0xb, 80], vec![0; 18]].concat());
    // LC_LOAD_DYLINKER: the name at offset 12, the command padded to 32.
    assert_eq!(words(at(8), 2), [0xe, 32]);
    assert_eq!(u32_at(&b, at(8) + 8), 12);
    assert_eq!(cstr(at(8) + 12), "/usr/lib/dyld");
    // LC_BUILD_VERSION: macOS, minos 12.0, sdk 12.0, no tools.
    assert_eq!(words(at(10), 6), [0x32, 24, 1, 0xc0000, 0xc0000, 0]);
    // LC_MAIN: entryoff 0x4000 + 0x10, stacksize 0.
    assert_eq!(words(at(11), 2), [0x8000_0028, 24]);
    assert_eq!(
        (u64_at(&b, at(11) + 8), u64_at(&b, at(11) + 16)),
        (0x4010, 0)
    );
    // LC_LOAD_DYLIB: the name at offset 24, padded to 56; timestamp 2, versions 1.0.0.
    assert_eq!(words(at(12), 6), [0xc, 56, 24, 2, 0x10000, 0x10000]);
    assert_eq!(cstr(at(12) + 24), "/usr/lib/libSystem.B.dylib");
}

/// The 16 UUID bytes of an image, and the offset of the `LC_UUID` command.
fn uuid(b: &[u8]) -> ([u8; 16], usize) {
    let at = commands(b)[9].1;
    assert_eq!(u32_at(b, at), 0x1b);
    assert_eq!(u32_at(b, at + 4), 24);
    (b[at + 8..at + 24].try_into().unwrap(), at + 8)
}

#[test]
fn the_uuid_hashes_the_image_with_the_uuid_zeroed() {
    let mut b = write(&image()).unwrap();
    let (id, at) = uuid(&b);
    // The file size of `__TEXT`, read from its segment command, is what the signature records.
    let text_file_size = segments(&b)
        .into_iter()
        .find(|s| s.0 == "__TEXT")
        .map(|s| s.1[3])
        .unwrap();
    b[at..at + 16].fill(0);
    // The image the UUID hashed was signed with the zeroed UUID: sign it again that way.
    let off = u32_at(&b, commands(&b).last().unwrap().1 + 8) as usize;
    b.truncate(off);
    let signature = sign::signature(&b, text_file_size);
    b.extend_from_slice(&signature);
    let sha = sha256::digest(&b);
    // The first 16 bytes of the hash, with the version nibble 4 and the variant bits 10.
    let mut want: [u8; 16] = sha[..16].try_into().unwrap();
    want[6] = want[6] & 0x0f | 0x40;
    want[8] = want[8] & 0x3f | 0x80;
    assert_eq!(id, want);
    assert_eq!((id[6] >> 4, id[8] >> 6), (4, 2));
}

#[test]
fn the_uuid_is_stable_and_changes_with_one_code_byte() {
    let first = uuid(&write(&image()).unwrap()).0;
    assert_eq!(first, uuid(&write(&image()).unwrap()).0);
    let mut other = image();
    other.code[0x20] ^= 1;
    assert_ne!(first, uuid(&write(&other).unwrap()).0);
}

#[test]
fn linkedit_takes_whole_pages_and_at_least_one() {
    let sizes = [0, 1, 0x4000, 0x4001, 0x2_0000].map(linkedit_vmsize);
    assert_eq!(sizes, [0x4000, 0x4000, 0x4000, 0x8000, 0x2_0000]);
}

#[test]
fn an_image_with_no_data_has_an_empty_data_segment_before_linkedit() {
    let img = Image {
        data_size: 0,
        ..image()
    };
    assert_eq!(layout(0x48, 0x30, 18).data_address, 0x1_0000_c000);
    let segs = segments(&write(&img).unwrap());
    let bss = ("__bss".to_string(), 0x1_0000_c000, 0, 0, 3, 1);
    assert_eq!(segs[3].1, [0x1_0000_c000, 0, 0, 0]);
    assert_eq!(segs[3].3, [bss]);
    assert_eq!(segs[4].1, [0x1_0000_c000, 0x4000, 0xc000, LINKEDIT]);
}

#[test]
fn rodata_pointers_become_rebases_after_the_binds_in_one_chain() {
    let mut img = image();
    img.rodata[..8].copy_from_slice(&0x1_0000_80a0u64.to_le_bytes());
    img.rodata[0x10..0x18].copy_from_slice(&0x1_0000_4010u64.to_le_bytes());
    img.pointers = vec![0, 0x10];
    let b = write(&img).unwrap();
    // The last bind (slot 17, at 136) now chains to the rebase at 144 (8 bytes, 2 strides),
    // which chains to the one at 160 (16 bytes, 4 strides); the targets are offsets from
    // __TEXT (0x1_0000_0000), in the low 36 bits.
    assert_eq!(u64_at(&b, 0x8000 + 8 * 17), 1 << 63 | 2 << 51 | 17);
    assert_eq!(u64_at(&b, 0x8090), 4 << 51 | 0x80a0);
    assert_eq!(u64_at(&b, 0x80a0), 0x4010);
    assert_eq!(b[0x8098..0x80a0], img.rodata[8..0x10]);
    let mut below = image();
    below.pointers = vec![0];
    assert!(write(&below).is_err(), "a zero word is below __TEXT");
    below.pointers = vec![0x2c];
    assert!(write(&below).is_err(), "a word past the rodata");
    // The image's data ends at 0x1_0001_0000 (the __DATA page after 0x1_0000_c000).
    below.pointers = vec![0];
    below.rodata[..8].copy_from_slice(&0x1_0001_0000u64.to_le_bytes());
    assert!(write(&below).is_err(), "a target past the image");
}

type Pairs = Vec<(u64, u64)>;

/// Decodes the fixups of an image from its bytes alone: `LC_DYLD_CHAINED_FIXUPS`, the starts
/// in the blob, then each chain through the words in the file. Returns the binds as
/// (offset in `__DATA_CONST`, ordinal) and the rebases as (offset, target).
fn decode_fixups(b: &[u8]) -> (Pairs, Pairs) {
    let cmd = commands(b)
        .into_iter()
        .find(|c| c.0 == 0x8000_0034)
        .unwrap()
        .1;
    let (data, size) = (u32_at(b, cmd + 8) as usize, u32_at(b, cmd + 12) as usize);
    let blob = &b[data..data + size];
    let starts = u32_at(blob, 4) as usize;
    let segs = segments(b);
    assert_eq!(u32_at(blob, starts) as usize, segs.len());
    let (mut binds, mut rebases) = (vec![], vec![]);
    for (i, seg) in segs.iter().enumerate() {
        let rel = u32_at(blob, starts + 4 + 4 * i) as usize;
        if rel == 0 {
            continue;
        }
        assert_eq!(seg.0, "__DATA_CONST");
        let s = starts + rel;
        let page_size = u16::from_le_bytes([blob[s + 4], blob[s + 5]]) as usize;
        assert_eq!((page_size, blob[s + 6]), (0x4000, 6));
        // segment_offset: the segment's offset in memory from the start of the image.
        assert_eq!(u64_at(blob, s + 8), seg.1[0] - 0x1_0000_0000);
        let pages = u16::from_le_bytes([blob[s + 20], blob[s + 21]]) as usize;
        assert_eq!(pages as u64, seg.1[1] / 0x4000);
        for page in 0..pages {
            let start = u16::from_le_bytes([blob[s + 22 + 2 * page], blob[s + 23 + 2 * page]]);
            if start == 0xffff {
                continue;
            }
            let mut off = page * page_size + start as usize;
            loop {
                let w = u64_at(b, seg.1[2] as usize + off);
                if w >> 63 == 1 {
                    binds.push((off as u64, w & 0xff_ffff));
                } else {
                    rebases.push((off as u64, w & ((1 << 36) - 1)));
                }
                let next = (w >> 51 & 0xfff) as usize;
                if next == 0 {
                    break;
                }
                off += 4 * next;
            }
        }
    }
    (binds, rebases)
}

#[test]
fn the_fixups_decode_from_the_written_file_across_two_pages() {
    // 0x4100 bytes of rodata after 144 bytes of got: __DATA_CONST has two pages, and the
    // pointers (rodata offsets) sit on both sides of the page boundary at segment offset 0x4000.
    let offsets = [0usize, 0x10, 0x3f60, 0x3f68, 0x3f70, 0x4000];
    let mut img = Image {
        rodata: vec![0; 0x4100],
        pointers: offsets.to_vec(),
        ..image()
    };
    let mut want = vec![];
    for (k, &at) in offsets.iter().enumerate() {
        let target = 0x4000 + 8 * k as u64;
        img.rodata[at..at + 8].copy_from_slice(&(0x1_0000_0000 + target).to_le_bytes());
        want.push((144 + at as u64, target));
    }
    let b = write(&img).unwrap();
    let (binds, rebases) = decode_fixups(&b);
    assert_eq!(binds, (0..18).map(|i| (8 * i, i)).collect::<Vec<_>>());
    assert_eq!(rebases, want);
    // Pages 0 and 1 both hold rebases (segment offsets 0x3ff8 and 0x4000).
    assert!(want.iter().any(|w| w.0 >= 0x4000) && want.iter().any(|w| w.0 < 0x4000));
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
fn load_commands_that_do_not_fit_the_first_page_are_an_error_not_cut_short() {
    let mut full = vec![7u8; PAGE as usize];
    assert!(pad_header(&mut full).is_ok());
    assert_eq!(full.len(), PAGE as usize);
    let mut over = vec![7u8; PAGE as usize + 1];
    let err = pad_header(&mut over).unwrap_err();
    assert!(err.contains("16385 bytes"), "{err}");
    assert_eq!(over.len(), PAGE as usize + 1);
    let mut short = vec![7u8; 100];
    pad_header(&mut short).unwrap();
    assert_eq!((short.len(), short[99], short[100]), (PAGE as usize, 7, 0));
}

#[test]
fn layout_puts_each_piece_on_the_page_after_the_last() {
    // 0x48 bytes of code, 0x30 of rodata, 18 imports, 0x100 of data: B13 by hand.
    let l = layout(0x48, 0x30, 18);
    assert_eq!(l.code_address, 0x1_0000_4000);
    assert_eq!(l.got_address, 0x1_0000_8000);
    assert_eq!(l.rodata_address, 0x1_0000_8090);
    assert_eq!(l.data_address, 0x1_0000_c000);
    // A larger code and rodata move everything after them.
    let l = layout(0x4001, 0x4000, 18);
    assert_eq!(l.got_address, 0x1_0000_c000);
    assert_eq!(l.rodata_address, 0x1_0000_c090);
    assert_eq!(l.data_address, 0x1_0001_4000);
}
