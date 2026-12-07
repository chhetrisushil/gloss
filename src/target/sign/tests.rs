use super::*;
use crate::target::macho::{self, Image};

const IMPORTS: [&str; 2] = ["x", "y"];

/// An image with 3 pages of code, so the file has 7 pages of signed bytes and a short last one.
fn written() -> Vec<u8> {
    let img = Image {
        code: (0..0x8100).map(|i| (i * 7) as u8).collect(),
        entry: 0,
        rodata: vec![5; 0x30],
        pointers: vec![],
        imports: &IMPORTS,
        data_size: 0x10,
    };
    macho::write(&img).unwrap()
}

fn le32(b: &[u8], at: usize) -> usize {
    u32::from_le_bytes(b[at..at + 4].try_into().unwrap()) as usize
}

fn be32(b: &[u8], at: usize) -> usize {
    u32::from_be_bytes(b[at..at + 4].try_into().unwrap()) as usize
}

fn be64(b: &[u8], at: usize) -> u64 {
    u64::from_be_bytes(b[at..at + 8].try_into().unwrap())
}

/// The `LC_CODE_SIGNATURE` command's (dataoff, datasize), and that it is the last command.
fn signature_command(b: &[u8]) -> (usize, usize) {
    let mut at = 32;
    let n = le32(b, 16);
    for i in 0..n {
        if le32(b, at) == 0x1d {
            assert_eq!(i, n - 1, "the last command");
            assert_eq!(le32(b, at + 4), 16);
            return (le32(b, at + 8), le32(b, at + 12));
        }
        at += le32(b, at + 4);
    }
    panic!("no LC_CODE_SIGNATURE");
}

#[test]
fn the_fields_read_back_big_endian() {
    let b = written();
    let (off, len) = signature_command(&b);
    let s = &b[off..];
    let text = 0x4000 + 0x8100usize.next_multiple_of(0x4000);
    let slots = off.div_ceil(4096);
    assert_eq!(slots, 21);
    // The SuperBlob: one entry, the CodeDirectory (type 0) right after the index.
    assert_eq!(be32(s, 0), 0xfade_0cc0);
    assert_eq!(be32(s, 4), 20 + 88 + 14 + 32 * slots);
    assert_eq!((be32(s, 8), be32(s, 12), be32(s, 16)), (1, 0, 20));
    let cd = &s[20..];
    assert_eq!(be32(cd, 0), 0xfade_0c02);
    assert_eq!(be32(cd, 4), 88 + 14 + 32 * slots);
    assert_eq!((be32(cd, 8), be32(cd, 12)), (0x2_0400, 0x2_0002));
    assert_eq!((be32(cd, 16), be32(cd, 20)), (88 + 14, 88));
    assert_eq!((be32(cd, 24), be32(cd, 28), be32(cd, 32)), (0, slots, off));
    // hashSize 32, hashType 2 (sha256), platform 0, pageSize 12.
    assert_eq!(cd[36..40], [32, 2, 0, 12]);
    assert_eq!(cd[40..56], [0; 16]);
    assert_eq!(be64(cd, 56), 0);
    assert_eq!(
        (be64(cd, 64), be64(cd, 72), be64(cd, 80)),
        (0, text as u64, 1)
    );
    assert_eq!(&cd[88..102], b"gloss-program\0");
    assert_eq!(len, size(off));
    assert_eq!(len % 8, 0);
}

#[test]
fn every_code_slot_is_the_digest_of_its_page() {
    let b = written();
    let (off, _) = signature_command(&b);
    let hashes = &b[off + 20 + 88 + 14..];
    let pages: Vec<&[u8]> = b[..off].chunks(4096).collect();
    assert_eq!(pages.last().unwrap().len(), off % 4096);
    for (i, page) in pages.iter().enumerate() {
        assert_eq!(hashes[32 * i..32 * i + 32], sha256::digest(page));
    }
}

#[test]
fn the_signature_ends_the_file_and_size_is_its_length() {
    let b = written();
    let (off, len) = signature_command(&b);
    assert_eq!(off % 16, 0);
    assert_eq!(off + len, b.len());
    assert_eq!(b.len() - off, size(off));
    // __LINKEDIT (the last segment) ends there too.
    let mut at = 32;
    let mut linkedit = None;
    for _ in 0..le32(&b, 16) {
        if le32(&b, at) == 0x19 && b[at + 8..at + 24] == *b"__LINKEDIT\0\0\0\0\0\0" {
            linkedit = Some(at);
        }
        at += le32(&b, at + 4);
    }
    let at = linkedit.unwrap();
    let u64_at = |at: usize| u64::from_le_bytes(b[at..at + 8].try_into().unwrap()) as usize;
    assert_eq!(u64_at(at + 40) + u64_at(at + 48), b.len());
    assert!(u64_at(at + 32) >= u64_at(at + 48));
}

#[test]
fn a_change_before_the_limit_changes_the_matching_slot_only() {
    let img = |code_byte: Option<usize>| {
        let mut code: Vec<u8> = (0..0x8100).map(|i| (i * 7) as u8).collect();
        if let Some(at) = code_byte {
            code[at] ^= 1;
        }
        Image {
            code,
            entry: 0,
            rodata: vec![5; 0x30],
            pointers: vec![],
            imports: &IMPORTS,
            data_size: 0x10,
        }
    };
    let base = macho::write(&img(None)).unwrap();
    let (off, _) = signature_command(&base);
    let slot = |b: &[u8], i: usize| b[off + 122 + 32 * i..off + 154 + 32 * i].to_vec();
    // Code byte 0x2005 is at file offset 0x6005: page 6.
    let other = macho::write(&img(Some(0x2005))).unwrap();
    for i in 0..off.div_ceil(4096) {
        // Page 0 holds the UUID, which hashes the whole image, so it changes too.
        let same = slot(&base, i) == slot(&other, i);
        assert_eq!(same, i != 6 && i != 0, "slot {i}");
    }
}

#[test]
fn a_file_the_u32_fields_cannot_describe_is_refused_without_building_it() {
    // `size` is pure, so the end of a 4 GiB file is known without making one.
    // Signed bytes just under 4 GiB leave no room for the signature that follows them.
    let err = check_fits(0xffff_f000).unwrap_err();
    assert!(err.contains("4 GiB"), "{err}");
    assert!(check_fits(u32::MAX as usize).is_err());
    assert!(check_fits(0xf000_0000).is_ok());
    assert!(check_fits(0x1_0000).is_ok());
}

#[test]
fn signature_of_a_short_image_has_one_short_slot() {
    let image = [9u8; 100];
    let s = signature(&image, 0x4000);
    assert_eq!(s.len(), size(100));
    assert_eq!(be32(&s, 20 + 28), 1);
    assert_eq!(be32(&s, 20 + 32), 100);
    assert_eq!(s[122..154], sha256::digest(&image));
}
