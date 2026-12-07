use std::collections::HashMap;

use super::Os;
use super::encode::RefKind;
use super::lower::lower_function_for;
use super::macos::IMPORTS;
use super::macos_program::{assemble, build, executable};
use crate::ir::Module;
use crate::runtime::{routines, stack_init_from_top};
use crate::target::Sym;
use crate::target::macho::layout;

/// Where the code starts in the file and in memory: after the header page.
const CODE_OFFSET: usize = 0x4000;

fn small_module() -> Module {
    let (_, checked) = crate::check_program("feature start\n  show 1 + 2\n");
    let c = checked.unwrap();
    crate::lower::lower(c.program(), &c.types, c.src()).unwrap()
}

fn word(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap())
}

/// The address an `adrp` at `pc` names, less its low twelve bits.
fn adrp_page(adrp: u32, pc: u64) -> u64 {
    assert_eq!(adrp & 0x9f00_0000, 0x9000_0000, "not an adrp: {adrp:#x}");
    let imm = i64::from((adrp >> 29) & 3) | i64::from((adrp >> 5) & 0x7_ffff) << 2;
    let imm = (imm << 43) >> 43;
    ((pc & !0xfff) as i64 + (imm << 12)) as u64
}

#[test]
fn every_adrp_pair_decodes_back_to_its_layout_address() {
    let m = small_module();
    let bytes = executable(&m).unwrap();
    let b = build(&m).unwrap();
    let l = b.layout;
    let (mut imports, mut others) = (0, 0);
    for pair in b.code.refs.chunks(2) {
        let [page, low] = pair else {
            panic!("an odd data reference")
        };
        assert_eq!(page.kind, RefKind::Page21);
        assert_eq!((low.at, &low.sym), (page.at + 4, &page.sym));
        let w = word(&bytes, CODE_OFFSET + low.at);
        let pc = l.code_address + page.at as u64;
        let page_addr = adrp_page(word(&bytes, CODE_OFFSET + page.at), pc);
        let got = match low.kind {
            RefKind::Lo12 => {
                assert_eq!(w & 0xffc0_0000, 0x9100_0000, "not an add: {w:#x}");
                page_addr + u64::from((w >> 10) & 0xfff)
            }
            RefKind::Lo12Scaled8 => {
                assert_eq!(w & 0xffc0_0000, 0xf940_0000, "not an ldr: {w:#x}");
                page_addr + 8 * u64::from((w >> 10) & 0xfff)
            }
            RefKind::Page21 => panic!("two pages in a row"),
        };
        let want = match &page.sym {
            Sym::Import(n) => {
                imports += 1;
                assert_eq!(low.kind, RefKind::Lo12Scaled8);
                l.got_address + 8 * IMPORTS.iter().position(|i| i == n).unwrap() as u64
            }
            Sym::Text(i) => {
                others += 1;
                l.rodata_address + b.rodata.texts[*i as usize] as u64
            }
            Sym::Desc(i) => {
                others += 1;
                l.rodata_address + b.rodata.descs[*i as usize] as u64
            }
            Sym::Global(g) => {
                others += 1;
                l.data_address + b.globals[g] as u64
            }
            Sym::Label(_) => panic!("a label is not a data reference"),
        };
        assert_eq!(got, want, "{:?}", page.sym);
    }
    assert!(
        imports > 2 && others > 3,
        "{imports} imports, {others} others"
    );
}

#[test]
fn the_layout_matches_the_encoded_sizes() {
    let m = small_module();
    let b = build(&m).unwrap();
    let code_len = b.code.words.len() * 4;
    let want = layout(code_len, b.rodata.bytes.len(), IMPORTS.len(), b.data_size);
    assert_eq!(b.layout, want);
}

#[test]
fn the_entry_offset_is_start() {
    let m = small_module();
    let bytes = executable(&m).unwrap();
    let b = build(&m).unwrap();
    let start = b.code.labels["_start"];
    // LC_MAIN's entryoff is a file offset: the header page plus `_start`.
    let at = bytes
        .windows(8)
        .position(|w| w == ((CODE_OFFSET + start) as u64).to_le_bytes())
        .expect("the entry offset is in a load command");
    assert!(at < CODE_OFFSET, "in the header at {at}");
    assert_eq!(&bytes[..4], &0xfeed_facf_u32.to_le_bytes());
}

#[test]
fn the_assembled_routines_have_one_stack_init_and_it_is_the_one_from_the_top() {
    let m = small_module();
    let a = assemble(&m).unwrap();
    let named: Vec<_> = a
        .routines
        .iter()
        .filter(|r| r.name == "stack_init")
        .collect();
    assert_eq!(named.len(), 1);
    let params: HashMap<String, u32> = m
        .functions
        .iter()
        .map(|f| (f.name.clone(), f.params))
        .collect();
    let lowered = |f| lower_function_for(Os::Macos, &f, &params).unwrap();
    assert_eq!(named[0].code, lowered(stack_init_from_top()));
    let linux = routines()
        .into_iter()
        .find(|f| f.name == "stack_init")
        .unwrap();
    assert_ne!(named[0].code, lowered(linux));
}
