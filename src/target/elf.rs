//! A static ELF64 executable for x86-64 or arm64 Linux: code, read-only data and a zeroed data segment.

use std::collections::HashMap;

use super::Sym;
use super::x86_64::encode::Fixup;
use crate::ir::Global;

pub const CODE_BASE: u64 = 0x40_0000;
pub const RODATA_BASE: u64 = 0x1000_0000;
pub const DATA_BASE: u64 = 0x2000_0000;

pub const EM_X86_64: u16 = 62;
pub const EM_AARCH64: u16 = 183;

const EHDR_SIZE: usize = 64;
const PHDR_SIZE: usize = 56;
const PHDR_COUNT: usize = 4;
const HEADERS: usize = EHDR_SIZE + PHDR_SIZE * PHDR_COUNT;

const PT_LOAD: u32 = 1;
const PT_GNU_STACK: u32 = 0x6474_e551;
const PF_X: u32 = 1;
const PF_W: u32 = 2;
const PF_R: u32 = 4;

/// Everything the writer needs to lay out one executable.
pub struct Image {
    pub machine: u16, // `e_machine`: `EM_X86_64` or `EM_AARCH64`
    pub align: u64,   // segment alignment: 0x1000 on x86-64, 0x10000 on arm64
    pub code: Vec<u8>,
    pub entry: usize,
    pub fixups: Vec<Fixup>,
    pub rodata: Vec<u8>,
    pub symbols: HashMap<Sym, usize>, // offsets into `rodata`
    pub data_size: usize,
    pub globals: HashMap<Global, usize>, // offsets into the zeroed data segment
}

struct Segment {
    kind: u32,
    flags: u32,
    offset: u64,
    vaddr: u64,
    filesz: u64,
    memsz: u64,
}

fn align_up(n: u64, align: u64) -> u64 {
    n.div_ceil(align) * align
}

/// The address of the first code byte, just after the headers.
pub fn code_address() -> u64 {
    CODE_BASE + HEADERS as u64
}

/// The address of a data symbol in the laid-out executable.
pub(crate) fn target_address(img: &Image, sym: &Sym) -> Result<u64, String> {
    let missing = || format!("no address for {sym:?}");
    match sym {
        Sym::Text(_) | Sym::Desc(_) => {
            let off = img.symbols.get(sym).ok_or_else(missing)?;
            Ok(RODATA_BASE + *off as u64)
        }
        Sym::Global(g) => {
            let off = img.globals.get(g).ok_or_else(missing)?;
            Ok(DATA_BASE + *off as u64)
        }
        Sym::Label(_) => Err(format!("label {sym:?} is still unresolved")),
        Sym::Import(_) => Err(missing()),
    }
}

fn patched_code(img: &Image) -> Result<Vec<u8>, String> {
    let mut code = img.code.clone();
    for f in &img.fixups {
        let bad = || {
            format!(
                "fixup to {:?} at {}..{} is outside the code",
                f.target, f.at, f.end
            )
        };
        let field_end =
            f.at.checked_add(4)
                .filter(|e| *e <= f.end && f.end <= code.len());
        let field_end = field_end.ok_or_else(bad)?;
        let end = CODE_BASE + (HEADERS + f.end) as u64;
        let disp = target_address(img, &f.target)? as i64 - end as i64;
        let disp =
            i32::try_from(disp).map_err(|_| format!("{:?} is out of rel32 reach", f.target))?;
        code[f.at..field_end].copy_from_slice(&disp.to_le_bytes());
    }
    Ok(code)
}

/// Appends little-endian fields (value, width in bytes).
fn put(out: &mut Vec<u8>, fields: &[(u64, usize)]) {
    for (v, width) in fields {
        out.extend_from_slice(&v.to_le_bytes()[..*width]);
    }
}

fn put_header(out: &mut Vec<u8>, machine: u16, entry: u64) {
    out.extend_from_slice(&[0x7f, b'E', b'L', b'F', 2, 1, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    let (eh, ph, n) = (EHDR_SIZE as u64, PHDR_SIZE as u64, PHDR_COUNT as u64);
    let machine = u64::from(machine);
    put(
        out,
        &[
            (2, 2),
            (machine, 2),
            (1, 4),
            (entry, 8),
            (eh, 8),
            (0, 8),
            (0, 4),
        ],
    );
    put(out, &[(eh, 2), (ph, 2), (n, 2), (64, 2), (0, 2), (0, 2)]);
}

fn put_segment(out: &mut Vec<u8>, s: &Segment, align: u64) {
    let (kind, flags) = (u64::from(s.kind), u64::from(s.flags));
    put(
        out,
        &[
            (kind, 4),
            (flags, 4),
            (s.offset, 8),
            (s.vaddr, 8),
            (s.vaddr, 8),
        ],
    );
    put(out, &[(s.filesz, 8), (s.memsz, 8), (align, 8)]);
}

fn load(flags: u32, offset: u64, vaddr: u64, filesz: u64, memsz: u64) -> Segment {
    Segment {
        kind: PT_LOAD,
        flags,
        offset,
        vaddr,
        filesz,
        memsz,
    }
}

/// Lays out the executable. A data size of 0 still gets `p_memsz = 8`, so the layout is
/// uniform. File offsets are page aligned, as the addresses are; the file is padded to
/// the data segment's offset.
pub fn write(img: &Image) -> Result<Vec<u8>, String> {
    if img.entry >= img.code.len() {
        return Err(format!("entry {} lies outside the code", img.entry));
    }
    if !img.align.is_power_of_two() || img.align < 0x1000 {
        return Err(format!(
            "segment alignment {:#x} is not a power of two of at least 0x1000",
            img.align
        ));
    }
    let code = patched_code(img)?;
    let code_end = (HEADERS + code.len()) as u64;
    let rodata_len = img.rodata.len() as u64;
    if code_end > RODATA_BASE - CODE_BASE {
        return Err(format!(
            "{code_end} bytes of code overlap the read-only data"
        ));
    }
    if rodata_len > DATA_BASE - RODATA_BASE {
        return Err(format!(
            "{rodata_len} bytes of read-only data overlap the data segment"
        ));
    }
    let rodata_off = align_up(code_end, img.align);
    let data_off = align_up(rodata_off + rodata_len, img.align);
    let segments = [
        load(PF_R | PF_X, 0, CODE_BASE, code_end, code_end),
        load(PF_R, rodata_off, RODATA_BASE, rodata_len, rodata_len),
        load(
            PF_R | PF_W,
            data_off,
            DATA_BASE,
            0,
            (img.data_size as u64).max(8),
        ),
        Segment {
            kind: PT_GNU_STACK,
            flags: PF_R | PF_W,
            offset: 0,
            vaddr: 0,
            filesz: 0,
            memsz: 0,
        },
    ];
    let mut out = Vec::new();
    put_header(&mut out, img.machine, code_address() + img.entry as u64);
    for s in &segments {
        put_segment(&mut out, s, img.align);
    }
    out.extend_from_slice(&code);
    out.resize(rodata_off as usize, 0);
    out.extend_from_slice(&img.rodata);
    out.resize(data_off as usize, 0);
    Ok(out)
}

#[cfg(test)]
mod tests;
