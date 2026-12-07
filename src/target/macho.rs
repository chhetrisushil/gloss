//! A Mach-O executable for arm64 macOS: the header, five segments and the load commands.
//! The chained fixups are in `fixups`; the ad-hoc code signature, which ends the file, is in
//! `sign`.

use super::{sha256, sign};

pub mod fixups;
use fixups::{Fixup, FixupKind};

const PAGE: u64 = 0x4000;
const BASE: u64 = 0x1_0000_0000;

/// Where the pieces of an image sit in memory.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Layout {
    pub code_address: u64,
    pub got_address: u64,
    pub rodata_address: u64,
    pub data_address: u64,
}

/// Everything the writer needs to lay out one executable.
pub struct Image {
    pub code: Vec<u8>,
    pub entry: usize,
    pub rodata: Vec<u8>,
    /// Offsets in `rodata` of the words that hold addresses (`write` turns them into rebases).
    pub pointers: Vec<usize>,
    pub imports: &'static [&'static str],
    pub data_size: usize,
}

fn align_up(n: u64, align: u64) -> u64 {
    n.div_ceil(align) * align
}

/// The sizes `layout` and `write` both use.
struct Plan {
    /// The `__TEXT` segment: the header page, then the code's pages.
    text_size: u64,
    got_size: u64,
    /// The `__DATA_CONST` segment: the `__got`, then the rodata, rounded up to pages.
    const_seg_size: u64,
}

fn plan(code_len: usize, rodata_len: usize, imports: usize) -> Plan {
    let got_size = 8 * imports as u64;
    Plan {
        text_size: PAGE + align_up(code_len as u64, PAGE),
        got_size,
        const_seg_size: align_up(got_size + rodata_len as u64, PAGE),
    }
}

impl Plan {
    fn layout(&self) -> Layout {
        let got_address = BASE + self.text_size;
        Layout {
            code_address: BASE + PAGE,
            got_address,
            rodata_address: got_address + self.got_size,
            data_address: got_address + self.const_seg_size,
        }
    }
}

/// The addresses of the pieces of an image with these sizes. The zeroed data starts a page
/// after the read-only data and takes no room in the file, so its size does not matter here.
pub fn layout(code_len: usize, rodata_len: usize, imports: usize) -> Layout {
    plan(code_len, rodata_len, imports).layout()
}

const MH_MAGIC_64: u32 = 0xfeed_facf;
const CPU_TYPE_ARM64: u32 = 0x0100_000c;
const MH_EXECUTE: u32 = 2;
/// `MH_NOUNDEFS | MH_DYLDLINK | MH_TWOLEVEL | MH_PIE`, as ld writes.
const FLAGS: u32 = 0x0020_0085;
const LC_SEGMENT_64: u32 = 0x19;
/// `S_ATTR_PURE_INSTRUCTIONS | S_ATTR_SOME_INSTRUCTIONS`, as ld writes for `__text`.
const TEXT_FLAGS: u32 = 0x8000_0400;
const LC_SYMTAB: u32 = 0x2;
const LC_DYSYMTAB: u32 = 0xb;
const LC_LOAD_DYLIB: u32 = 0xc;
const LC_LOAD_DYLINKER: u32 = 0xe;
const LC_UUID: u32 = 0x1b;
const LC_BUILD_VERSION: u32 = 0x32;
const LC_MAIN: u32 = 0x8000_0028;
const LC_CODE_SIGNATURE: u32 = 0x1d;
const LC_DYLD_CHAINED_FIXUPS: u32 = 0x8000_0034;
const PLATFORM_MACOS: u32 = 1;
/// `S_REGULAR`, not `S_NON_LAZY_SYMBOL_POINTERS` (6): dyld aborts with "section __got
/// overflows indirect symbol table" on a pointer section without an indirect symbol table,
/// and the chained fixups fill the slots anyway (ruling R8).
const GOT_FLAGS: u32 = 0;
const S_ZEROFILL: u32 = 1;
const SG_READ_ONLY: u32 = 0x10;

struct Out(Vec<u8>);

impl Out {
    fn u32(&mut self, v: u32) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }

    fn u64(&mut self, v: u64) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }

    /// A name in a 16-byte field.
    fn name(&mut self, s: &str) {
        let mut field = [0u8; 16];
        field[..s.len()].copy_from_slice(s.as_bytes());
        self.0.extend_from_slice(&field);
    }
}

struct Section {
    name: &'static str,
    addr: u64,
    size: u64,
    offset: u32,
    align: u32,
    flags: u32,
}

struct Segment {
    name: &'static str,
    vm: (u64, u64),   // address, size
    file: (u64, u64), // offset, size
    prot: u32,
    flags: u32,
    sections: Vec<Section>,
}

impl Segment {
    fn emit(&self, o: &mut Out) {
        o.u32(LC_SEGMENT_64);
        o.u32(72 + 80 * self.sections.len() as u32);
        o.name(self.name);
        for v in [self.vm.0, self.vm.1, self.file.0, self.file.1] {
            o.u64(v);
        }
        o.u32(self.prot); // maxprot
        o.u32(self.prot); // initprot
        o.u32(self.sections.len() as u32);
        o.u32(self.flags);
        for s in &self.sections {
            o.name(s.name);
            o.name(self.name);
            o.u64(s.addr);
            o.u64(s.size);
            o.u32(s.offset);
            o.u32(s.align);
            o.u32(0); // reloff
            o.u32(0); // nreloc
            o.u32(s.flags);
            o.u32(0); // reserved1, 2 and 3
            o.u32(0);
            o.u32(0);
        }
    }
}

/// The memory size of `__LINKEDIT`: its file size in whole pages, at least one page, so the
/// file size never exceeds it (dyld and the kernel refuse that).
fn linkedit_vmsize(filesize: u64) -> u64 {
    align_up(filesize, PAGE).max(PAGE)
}

/// A load command: its number, its size (filled in), then what `body` writes, padded to 8.
fn command(id: u32, body: impl FnOnce(&mut Out)) -> Vec<u8> {
    let mut o = Out(vec![]);
    o.u32(id);
    o.u32(0);
    body(&mut o);
    o.0.resize(o.0.len().next_multiple_of(8), 0);
    let size = (o.0.len() as u32).to_le_bytes();
    o.0[4..8].copy_from_slice(&size);
    o.0
}

/// A load command that is a name after some `fields`, as `LC_LOAD_DYLINKER` (none) and
/// `LC_LOAD_DYLIB` (a timestamp and two versions) are.
fn named(id: u32, name: &str, fields: &[u32]) -> Vec<u8> {
    command(id, |o| {
        o.u32(12 + 4 * fields.len() as u32); // the name's offset
        fields.iter().for_each(|&f| o.u32(f));
        o.0.extend_from_slice(name.as_bytes());
        o.0.push(0);
    })
}

/// The load commands after the segments, in B13's order: the chained fixups (`fixups_len`
/// bytes at the start of `__LINKEDIT`), the symbol tables (empty, after them), dyld, the
/// build version, the entry point and `libSystem`.
fn other_commands(
    entry_off: u64,
    linkedit_off: u64,
    fixups_len: u64,
    uuid: [u8; 16],
    signature: (u64, u64),
) -> Vec<Vec<u8>> {
    let fixups = command(LC_DYLD_CHAINED_FIXUPS, |o| {
        o.u32(linkedit_off as u32);
        o.u32(fixups_len as u32);
    });
    let off = (linkedit_off + fixups_len) as u32;
    let symtab = command(LC_SYMTAB, |o| {
        [off, 0, off, 0].iter().for_each(|&v| o.u32(v))
    });
    let dysymtab = command(LC_DYSYMTAB, |o| (0..18).for_each(|_| o.u32(0)));
    let version = 0x000c_0000; // 12.0
    let build = command(LC_BUILD_VERSION, |o| {
        [PLATFORM_MACOS, version, version, 0]
            .iter()
            .for_each(|&v| o.u32(v));
    });
    let main = command(LC_MAIN, |o| {
        o.u64(entry_off);
        o.u64(0); // stacksize
    });
    vec![
        fixups,
        symtab,
        dysymtab,
        named(LC_LOAD_DYLINKER, "/usr/lib/dyld", &[]),
        command(LC_UUID, |o| o.0.extend_from_slice(&uuid)),
        build,
        main,
        named(
            LC_LOAD_DYLIB,
            "/usr/lib/libSystem.B.dylib",
            &[2, 0x10000, 0x10000],
        ),
        // The last command, as ld places it: the signature at the end of `__LINKEDIT`.
        command(LC_CODE_SIGNATURE, |o| {
            o.u32(signature.0 as u32);
            o.u32(signature.1 as u32);
        }),
    ]
}

/// Writes the executable, or says why the image cannot be written. The UUID is the first 16
/// bytes of the SHA-256 of the image with the UUID zeroed, marked as a version 4 variant 1
/// UUID, so the same program always gives the same bytes.
pub fn write(img: &Image) -> Result<Vec<u8>, String> {
    let mut uuid: [u8; 16] = sha256::digest(&build(img, [0; 16])?)[..16]
        .try_into()
        .unwrap();
    uuid[6] = uuid[6] & 0x0f | 0x40;
    uuid[8] = uuid[8] & 0x3f | 0x80;
    build(img, uuid)
}

/// Pads the header and load commands to the first page, where the code starts; an error if
/// the commands do not fit (a `resize` would cut them short).
fn pad_header(bytes: &mut Vec<u8>) -> Result<(), String> {
    if bytes.len() > PAGE as usize {
        return Err(format!(
            "the load commands take {} bytes, more than the {PAGE} bytes before the code",
            bytes.len()
        ));
    }
    bytes.resize(PAGE as usize, 0);
    Ok(())
}

fn build(img: &Image, uuid: [u8; 16]) -> Result<Vec<u8>, String> {
    if img.entry >= img.code.len() {
        return Err("the entry lies outside the code".into());
    }
    let p = plan(img.code.len(), img.rodata.len(), img.imports.len());
    let seg = |name, vm, file, prot, sections| Segment {
        name,
        vm,
        file,
        prot,
        flags: 0,
        sections,
    };
    let l = p.layout();
    let data_vm = align_up(img.data_size as u64, PAGE);
    let linkedit_off = p.text_size + p.const_seg_size;
    // The fixups of `__DATA_CONST`: a bind for each `__got` slot, a rebase for each address
    // in the rodata (its target is the word's value, as an offset from `__TEXT`).
    let mut fixups: Vec<Fixup> = (0..img.imports.len())
        .map(|i| Fixup {
            at: 8 * i as u64,
            kind: FixupKind::Bind(i as u32),
        })
        .collect();
    for &at in &img.pointers {
        let word = img
            .rodata
            .get(at..at + 8)
            .ok_or("a pointer lies outside the rodata")?;
        let target = u64::from_le_bytes(word.try_into().unwrap());
        let target = target
            .checked_sub(BASE)
            .filter(|&t| BASE + t < l.data_address + data_vm)
            .ok_or("a pointer lies outside the image")?;
        fixups.push(Fixup {
            at: p.got_size + at as u64,
            kind: FixupKind::Rebase(target),
        });
    }
    let chained = fixups::chains(&fixups, img.imports.len(), p.const_seg_size)?;
    // `__DATA_CONST` is segment 2 of 5; the blob names it by its memory offset from the image.
    // dyld looks up the C symbol names, which carry a leading underscore.
    let symbols: Vec<String> = img.imports.iter().map(|n| format!("_{n}")).collect();
    let names: Vec<&str> = symbols.iter().map(String::as_str).collect();
    let blob = fixups::encode(&chained, 5, 2, l.got_address - BASE, &names);
    // The signature starts 16-aligned after the blob; `__LINKEDIT` runs to its end.
    let sig_off = (linkedit_off + blob.len() as u64).next_multiple_of(16);
    // Every 32-bit file offset and size below is at most the end of the file.
    sign::check_fits(sig_off as usize)?;
    let sig_size = sign::size(sig_off as usize) as u64;
    let linkedit_size = sig_off + sig_size - linkedit_off;
    let section = |name, addr, size: usize, offset, flags| Section {
        name,
        addr,
        size: size as u64,
        offset,
        align: 3,
        flags,
    };
    let const_off = p.text_size as u32;
    let got = section(
        "__got",
        l.got_address,
        p.got_size as usize,
        const_off,
        GOT_FLAGS,
    );
    let konst_off = const_off + p.got_size as u32;
    let konst = section("__const", l.rodata_address, img.rodata.len(), konst_off, 0);
    let bss = section("__bss", l.data_address, img.data_size, 0, S_ZEROFILL);
    let text = Section {
        name: "__text",
        addr: l.code_address,
        size: img.code.len() as u64,
        offset: PAGE as u32,
        align: 2,
        flags: TEXT_FLAGS,
    };
    let segments = [
        seg("__PAGEZERO", (0, BASE), (0, 0), 0, vec![]),
        seg(
            "__TEXT",
            (BASE, p.text_size),
            (0, p.text_size),
            5,
            vec![text],
        ),
        Segment {
            flags: SG_READ_ONLY,
            ..seg(
                "__DATA_CONST",
                (l.got_address, p.const_seg_size),
                (p.text_size, p.const_seg_size),
                3,
                vec![got, konst],
            )
        },
        // `__bss` has no bytes in the file, so the segment takes none either.
        seg("__DATA", (l.data_address, data_vm), (0, 0), 3, vec![bss]),
        seg(
            "__LINKEDIT",
            (l.data_address + data_vm, linkedit_vmsize(linkedit_size)),
            (linkedit_off, linkedit_size),
            1,
            vec![],
        ),
    ];
    let mut cmds = Out(vec![]);
    for s in &segments {
        s.emit(&mut cmds);
    }
    let entry_off = PAGE + img.entry as u64;
    let others = other_commands(
        entry_off,
        linkedit_off,
        blob.len() as u64,
        uuid,
        (sig_off, sig_size),
    );
    for c in &others {
        cmds.0.extend_from_slice(c);
    }
    let mut o = Out(vec![]);
    o.u32(MH_MAGIC_64);
    o.u32(CPU_TYPE_ARM64);
    o.u32(0); // cpusubtype
    o.u32(MH_EXECUTE);
    o.u32((segments.len() + others.len()) as u32);
    o.u32(cmds.0.len() as u32);
    o.u32(FLAGS);
    o.u32(0); // reserved
    o.0.extend(cmds.0);
    pad_header(&mut o.0)?;
    o.0.extend_from_slice(&img.code);
    o.0.resize(konst_off as usize, 0); // the code's padding, then the zeroed got
    o.0.extend_from_slice(&img.rodata);
    for (at, word) in chained.words {
        let at = const_off as usize + at as usize;
        o.0[at..at + 8].copy_from_slice(&word.to_le_bytes());
    }
    o.0.resize(linkedit_off as usize, 0);
    o.0.extend_from_slice(&blob);
    o.0.resize(sig_off as usize, 0);
    let signature = sign::signature(&o.0, p.text_size);
    o.0.extend_from_slice(&signature);
    Ok(o.0)
}

#[cfg(test)]
mod tests;
