//! The ad-hoc code signature of a Mach-O file, in the form ld writes when it signs its own
//! output (flags `adhoc, linker-signed`): a SuperBlob with one entry, the CodeDirectory, no
//! special slots and no requirements. Every field is big-endian.

use super::sha256;

/// The name the CodeDirectory carries.
const IDENT: &str = "gloss-program";
const SUPERBLOB_MAGIC: u32 = 0xfade_0cc0;
const CODE_DIRECTORY_MAGIC: u32 = 0xfade_0c02;
/// The CodeDirectory version that has the executable-segment fields.
const VERSION: u32 = 0x2_0400;
/// `CS_ADHOC | CS_LINKER_SIGNED`.
const FLAGS: u32 = 0x2_0002;
const HASH_SIZE: u8 = 32;
/// `CS_HASHTYPE_SHA256`.
const HASH_TYPE: u8 = 2;
/// log2 of the 4 KiB page one code slot covers.
const PAGE_SHIFT: u8 = 12;
const PAGE: usize = 1 << PAGE_SHIFT;
/// `CS_EXECSEG_MAIN_BINARY`.
const EXEC_SEG_FLAGS: u64 = 1;
/// The SuperBlob header (magic, length, count) and its one index entry (type, offset).
const SUPERBLOB_LEN: usize = 12 + 8;
const CD_HEADER_LEN: usize = 88;

fn code_slots(code_limit: usize) -> usize {
    code_limit.div_ceil(PAGE)
}

fn directory_len(code_limit: usize) -> usize {
    CD_HEADER_LEN + IDENT.len() + 1 + HASH_SIZE as usize * code_slots(code_limit)
}

/// The length of the signature for a file whose first `code_limit` bytes it covers, padded to
/// 8 bytes as ld pads it.
pub fn size(code_limit: usize) -> usize {
    (SUPERBLOB_LEN + directory_len(code_limit)).next_multiple_of(8)
}

/// Whether a file whose first `code_limit` bytes are signed, and that ends with the signature,
/// still fits the 32-bit offsets and sizes of the Mach-O commands and of the signature.
pub fn check_fits(code_limit: usize) -> Result<(), String> {
    let end = code_limit as u64 + size(code_limit) as u64;
    if end > u64::from(u32::MAX) {
        return Err(format!(
            "the executable would be {end} bytes, more than the 4 GiB a Mach-O file offset holds"
        ));
    }
    Ok(())
}

/// The signature of `image`, which is every byte of the file before the signature's own file
/// offset: one code slot for each 4 KiB page. The image must pass `check_fits`, so every
/// 32-bit field below holds its value. `text_file_size` is the file size of `__TEXT`.
pub fn signature(image: &[u8], text_file_size: u64) -> Vec<u8> {
    let code_limit = image.len();
    let cd_len = directory_len(code_limit);
    let hash_offset = CD_HEADER_LEN + IDENT.len() + 1;
    let mut out = vec![];
    let u32 = |out: &mut Vec<u8>, v: u32| out.extend_from_slice(&v.to_be_bytes());
    let u64 = |out: &mut Vec<u8>, v: u64| out.extend_from_slice(&v.to_be_bytes());
    u32(&mut out, SUPERBLOB_MAGIC);
    u32(&mut out, (SUPERBLOB_LEN + cd_len) as u32);
    u32(&mut out, 1); // count
    u32(&mut out, 0); // the CodeDirectory is slot 0
    u32(&mut out, SUPERBLOB_LEN as u32);
    u32(&mut out, CODE_DIRECTORY_MAGIC);
    u32(&mut out, cd_len as u32);
    u32(&mut out, VERSION);
    u32(&mut out, FLAGS);
    u32(&mut out, hash_offset as u32);
    u32(&mut out, CD_HEADER_LEN as u32); // identOffset
    u32(&mut out, 0); // nSpecialSlots
    u32(&mut out, code_slots(code_limit) as u32);
    u32(&mut out, code_limit as u32);
    out.extend_from_slice(&[HASH_SIZE, HASH_TYPE, 0, PAGE_SHIFT]); // the platform is 0
    u32(&mut out, 0); // spare2
    u32(&mut out, 0); // scatterOffset
    u32(&mut out, 0); // teamOffset
    u32(&mut out, 0); // spare3
    u64(&mut out, 0); // codeLimit64
    u64(&mut out, 0); // execSegBase
    u64(&mut out, text_file_size); // execSegLimit
    u64(&mut out, EXEC_SEG_FLAGS);
    out.extend_from_slice(IDENT.as_bytes());
    out.push(0);
    for page in image.chunks(PAGE) {
        out.extend_from_slice(&sha256::digest(page));
    }
    out.resize(size(code_limit), 0);
    out
}

#[cfg(test)]
mod tests;
