//! An opt-in check on an arm64 Mac: the written Mach-O passes `codesign -v --strict` and runs
//! with only the signature our writer made (no `codesign -s`). Set `GLOSS_MACHO=1` to run it.

use gloss::target::macho::{self, Image};
use gloss::testrun::PrivateDir;
use std::os::unix::fs::OpenOptionsExt;
use std::process::Command;

/// The file offset of the signature: `dataoff` of the last load command, `LC_CODE_SIGNATURE`.
fn signature_offset(b: &[u8]) -> usize {
    let le32 = |at: usize| u32::from_le_bytes(b[at..at + 4].try_into().unwrap()) as usize;
    let mut at = 32;
    let mut last = at;
    for _ in 0..le32(16) {
        last = at;
        at += le32(at + 4);
    }
    assert_eq!(le32(last), 0x1d, "the last command is LC_CODE_SIGNATURE");
    le32(last + 8)
}

#[test]
fn an_image_signed_by_our_writer_verifies_and_exits_42() {
    if std::env::var("GLOSS_MACHO").as_deref() != Ok("1") {
        println!("macho run check skipped: set GLOSS_MACHO=1");
        return;
    }
    // `mov x0, #42` and `ret`.
    let code: Vec<u8> = [0xd280_0540u32, 0xd65f_03c0]
        .iter()
        .flat_map(|w| w.to_le_bytes())
        .collect();
    let img = Image {
        code,
        entry: 0,
        rodata: vec![],
        pointers: vec![],
        imports: &[],
        data_size: 0,
    };
    let bytes = macho::write(&img).unwrap();
    // `GLOSS_MACHO_OUT=file` also keeps a copy, for `codesign -d -vvvv` and `otool`.
    if let Ok(copy) = std::env::var("GLOSS_MACHO_OUT") {
        std::fs::write(copy, &bytes).unwrap();
    }
    let dir = PrivateDir::new().unwrap();
    let path = dir.path().join("prog");
    {
        use std::io::Write;
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o700)
            .open(&path)
            .unwrap();
        f.write_all(&bytes).unwrap();
    }
    let verify = Command::new("codesign")
        .args(["-v", "--strict"])
        .arg(&path)
        .output()
        .unwrap();
    assert!(
        verify.status.success(),
        "codesign -v --strict: {}",
        String::from_utf8_lossy(&verify.stderr)
    );
    // What codesign reads back from our signature: the identifier, the flags ld writes, and
    // one hash per 4 KiB page before the signature, with no special slots.
    let shown = Command::new("codesign")
        .args(["-d", "-vvvv"])
        .arg(&path)
        .output()
        .unwrap();
    let shown = String::from_utf8_lossy(&shown.stderr).into_owned();
    let signed = signature_offset(&bytes);
    let pages = signed.div_ceil(4096);
    assert!(shown.contains("Identifier=gloss-program\n"), "{shown}");
    assert!(
        shown.contains("flags=0x20002(adhoc,linker-signed)"),
        "{shown}"
    );
    assert!(shown.contains(&format!("hashes={pages}+0 ")), "{shown}");
    let run = Command::new(&path).status().unwrap();
    assert_eq!(run.code(), Some(42));
}
