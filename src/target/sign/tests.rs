use super::*;

/// A stand-in for the bytes before a signature: 2 pages and 100 bytes.
fn image() -> Vec<u8> {
    (0..0x2064).map(|i| (i * 7) as u8).collect()
}

fn be32(b: &[u8], at: usize) -> usize {
    u32::from_be_bytes(b[at..at + 4].try_into().unwrap()) as usize
}

fn be64(b: &[u8], at: usize) -> u64 {
    u64::from_be_bytes(b[at..at + 8].try_into().unwrap())
}

#[test]
fn the_fields_read_back_big_endian() {
    let img = image();
    let s = signature(&img, 0x8000);
    let slots = 3;
    // The SuperBlob: one entry, the CodeDirectory (type 0) right after the index.
    assert_eq!(be32(&s, 0), 0xfade_0cc0);
    assert_eq!(be32(&s, 4), 20 + 88 + 14 + 32 * slots);
    assert_eq!((be32(&s, 8), be32(&s, 12), be32(&s, 16)), (1, 0, 20));
    let cd = &s[20..];
    assert_eq!(be32(cd, 0), 0xfade_0c02);
    assert_eq!(be32(cd, 4), 88 + 14 + 32 * slots);
    assert_eq!((be32(cd, 8), be32(cd, 12)), (0x2_0400, 0x2_0002));
    assert_eq!((be32(cd, 16), be32(cd, 20)), (88 + 14, 88));
    let limit = img.len();
    assert_eq!(
        (be32(cd, 24), be32(cd, 28), be32(cd, 32)),
        (0, slots, limit)
    );
    // hashSize 32, hashType 2 (sha256), platform 0, pageSize 12.
    assert_eq!(cd[36..40], [32, 2, 0, 12]);
    assert_eq!(cd[40..56], [0; 16]);
    assert_eq!(be64(cd, 56), 0);
    assert_eq!((be64(cd, 64), be64(cd, 72), be64(cd, 80)), (0, 0x8000, 1));
    assert_eq!(&cd[88..102], b"gloss-program\0");
}

#[test]
fn every_code_slot_is_the_digest_of_its_page_and_the_last_is_short() {
    let img = image();
    let s = signature(&img, 0x8000);
    let hashes = &s[20 + 88 + 14..];
    let pages: Vec<&[u8]> = img.chunks(4096).collect();
    assert_eq!(pages.len(), 3);
    assert_eq!(pages[2].len(), 100);
    for (i, page) in pages.iter().enumerate() {
        assert_eq!(hashes[32 * i..32 * i + 32], sha256::digest(page));
    }
}

#[test]
fn size_is_the_length_padded_to_8() {
    for n in [0, 1, 100, 4096, 4097, 0x2064, 0xc0c0] {
        let s = signature(&vec![3; n], 0x4000);
        assert_eq!(s.len(), size(n), "{n}");
        assert_eq!(s.len() % 8, 0);
    }
    // 20 + 88 + 14 + 32 * 13 = 538, padded to 544.
    assert_eq!(size(0xc0c0), 544);
}

#[test]
fn a_change_in_one_page_changes_that_slot_only() {
    let mut other = image();
    other[0x1005] ^= 1;
    let (a, b) = (signature(&image(), 0x8000), signature(&other, 0x8000));
    let slot = |s: &[u8], i: usize| s[122 + 32 * i..154 + 32 * i].to_vec();
    for i in 0..3 {
        assert_eq!(slot(&a, i) == slot(&b, i), i != 1, "slot {i}");
    }
}
