use super::*;

fn be32(b: &[u8], at: usize) -> usize {
    u32::from_be_bytes(b[at..at + 4].try_into().unwrap()) as usize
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
