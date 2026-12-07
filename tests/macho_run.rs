//! An opt-in check on an arm64 Mac: the written Mach-O passes `codesign -v --strict` and runs
//! with only the signature our writer made (no `codesign -s`). Set `GLOSS_MACHO=1` to run it.

use gloss::target::macho::{self, Image};
use gloss::testrun::PrivateDir;
use std::os::unix::fs::OpenOptionsExt;
use std::process::Command;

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
    let run = Command::new(&path).status().unwrap();
    assert_eq!(run.code(), Some(42));
}
