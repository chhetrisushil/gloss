use super::encode::{DataRef, RefKind, encode};
use super::inst::{A, R};
use super::program::{assemble, executable, image, patch};
use crate::ir::{Data, Function, Global, Inst, Module, Reg};
use crate::target::Sym;
use crate::target::elf::{CODE_BASE, DATA_BASE, EM_AARCH64, RODATA_BASE, code_address};
use crate::target::layout::{data_layout, rodata};

fn small_module() -> Module {
    let (_, checked) = crate::check_program("feature start\n  show 1 + 2\n");
    let c = checked.unwrap();
    crate::lower::lower(c.program(), &c.types, c.src()).unwrap()
}

fn word(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap())
}

/// The address an `adrp` at `pc` and the `add` that follows it name.
fn decode_pair(adrp: u32, add: u32, pc: u64) -> u64 {
    assert_eq!(adrp & 0x9f00_0000, 0x9000_0000, "not an adrp: {adrp:#x}");
    assert_eq!(add & 0xffc0_0000, 0x9100_0000, "not an add: {add:#x}");
    let imm = i64::from((adrp >> 29) & 3) | i64::from((adrp >> 5) & 0x7_ffff) << 2;
    let imm = (imm << 43) >> 43; // sign extend 21 bits
    let page = ((pc & !0xfff) as i64 + (imm << 12)) as u64;
    page + u64::from((add >> 10) & 0xfff)
}

#[test]
fn a_function_with_the_reserved_prefix_is_refused() {
    let mut m = small_module();
    m.functions.push(Function {
        name: "arm64.mine".into(),
        params: 0,
        slots: 0,
        body: vec![Inst::Return],
    });
    let err = assemble(&m).err().unwrap();
    assert_eq!(err, "function arm64.mine uses the reserved arm64. prefix");
}

#[test]
fn assembly_lists_every_function_then_the_helpers() {
    let m = small_module();
    let names: Vec<String> = assemble(&m)
        .unwrap()
        .routines
        .into_iter()
        .map(|r| r.name)
        .collect();
    let mut want: Vec<String> = m.functions.iter().map(|f| f.name.clone()).collect();
    want.extend(super::arith::ENTRIES.map(String::from));
    assert_eq!(names, want);
}

#[test]
fn executable_is_an_arm64_elf_that_starts_at_start() {
    let m = small_module();
    let bytes = executable(&m).unwrap();
    assert_eq!(&bytes[..4], b"\x7fELF");
    assert_eq!(u16::from_le_bytes([bytes[18], bytes[19]]), EM_AARCH64);
    let xs = assemble(&m).unwrap().code();
    let start = encode(&xs).unwrap().labels["_start"];
    let entry = u64::from_le_bytes(bytes[24..32].try_into().unwrap());
    assert_eq!(entry, code_address() + start as u64);
    // 64 KiB segments, so 4, 16 and 64 KiB page kernels load it
    for i in 0..4 {
        let ph = 64 + 56 * i;
        let align = u64::from_le_bytes(bytes[ph + 48..ph + 56].try_into().unwrap());
        if u32::from_le_bytes(bytes[ph..ph + 4].try_into().unwrap()) == 1 {
            assert_eq!(align, 0x1_0000);
        }
    }
}

#[test]
fn a_feature_of_thirty_thousand_lines_builds_with_its_far_branches_relaxed() {
    // Every `add` can fail, and its failure code is at the end of the function.
    let mut text = String::from("feature start\n  set n to 0\n");
    for _ in 0..15_000 {
        text.push_str("  show n\n  add 1 to n\n");
    }
    let (_, checked) = crate::check_program(&text);
    let c = checked.unwrap();
    let m = crate::lower::lower(c.program(), &c.types, c.src()).unwrap();
    let far = |a: &&A| matches!(a, A::Label(l) if l.starts_with("Lf_start_far"));
    let relaxed = assemble(&m).unwrap().code().iter().filter(far).count();
    assert!(relaxed > 0, "some branch is out of reach of its label");
    let bytes = executable(&m).expect("the executable builds");
    assert_eq!(&bytes[..4], b"\x7fELF");
}

#[test]
fn assembly_concatenated_is_what_executable_encodes() {
    let m = small_module();
    let xs = assemble(&m).unwrap().code();
    assert_eq!(executable(&m).unwrap(), image(&m, &xs).unwrap());
}

#[test]
fn every_data_reference_decodes_back_to_its_symbol() {
    let m = small_module();
    let bytes = executable(&m).unwrap();
    let encoded = encode(&assemble(&m).unwrap().code()).unwrap();
    let (_, texts) = rodata(&m);
    let (globals, _) = data_layout(&m);
    let want = |sym: &Sym| match sym {
        Sym::Text(_) | Sym::Desc(_) => RODATA_BASE + texts[sym] as u64,
        Sym::Global(g) => DATA_BASE + globals[g] as u64,
        Sym::Label(_) => panic!("a label is not a data reference"),
        Sym::Import(_) => panic!("an import has no data address on Linux"),
    };
    let base = (code_address() - CODE_BASE) as usize;
    let pairs: Vec<_> = encoded.refs.chunks(2).collect();
    assert!(pairs.len() > 3, "the program refers to some data");
    for pair in pairs {
        let [page, low] = pair else {
            panic!("an odd data reference")
        };
        assert_eq!((page.kind, low.kind), (RefKind::Page21, RefKind::Lo12));
        assert_eq!(page.sym, low.sym);
        assert_eq!(low.at, page.at + 4);
        let pc = code_address() + page.at as u64;
        let got = decode_pair(
            word(&bytes, base + page.at),
            word(&bytes, base + low.at),
            pc,
        );
        assert_eq!(got, want(&page.sym), "{:?}", page.sym);
    }
}

#[test]
fn patching_reaches_symbols_below_in_and_above_the_page_of_the_pair() {
    let xs = [
        A::Adrp(R::X(0), Sym::Text(0)),
        A::AddLo(R::X(0), R::X(0), Sym::Text(0)),
    ];
    let encoded = encode(&xs).unwrap();
    // The pair at the start of the code and the same pair on a later code page.
    for at in [0, 0x2000_usize] {
        let mut words = vec![0; at / 4];
        words.extend(&encoded.words);
        let refs: Vec<DataRef> = encoded
            .refs
            .iter()
            .map(|r| DataRef {
                at: r.at + at,
                ..r.clone()
            })
            .collect();
        let pc = code_address() + at as u64;
        // below the code (a negative page offset), in the same page, above it and far above
        for target in [0x1000_u64, pc + 0x44, 0x1000_0abc, 0x2000_0fff] {
            let mut patched = words.clone();
            patch(&mut patched, &refs, |_| Ok(target)).unwrap();
            let (adrp, add) = (patched[at / 4], patched[at / 4 + 1]);
            assert_eq!(decode_pair(adrp, add, pc), target, "at {at:#x}");
            // the registers survive
            assert_eq!(adrp & 0x1f, 0);
            assert_eq!(add & 0x3ff, 0);
        }
    }
}

#[test]
fn a_page_out_of_adrp_reach_is_refused() {
    let r = vec![DataRef {
        at: 0,
        kind: RefKind::Page21,
        sym: Sym::Text(0),
    }];
    let mut words = vec![0x9000_0000];
    let err = patch(&mut words, &r, |_| Ok(1 << 40)).err().unwrap();
    assert!(err.contains("out of adrp reach"), "{err}");
}

#[test]
fn a_scaled_low_twelve_bit_reference_fills_the_address_over_eight() {
    let r = vec![DataRef {
        at: 0,
        kind: RefKind::Lo12Scaled8,
        sym: Sym::Import("write"),
    }];
    let mut words = vec![0xf940_0210];
    patch(&mut words, &r, |_| Ok(0x1_0000_0ff8)).unwrap();
    assert_eq!(words, vec![0xf940_0210 | 0x1ff << 10]);
    let err = patch(&mut [0xf940_0210], &r, |_| Ok(0x1_0000_0004)).unwrap_err();
    assert!(err.contains("not 8-aligned"), "{err}");
}

#[test]
fn a_reference_to_a_global_the_layout_left_out_is_refused() {
    // `show 1 + 2` never takes the address of `TestState`, so the layout leaves it out
    let m = small_module();
    let xs = [
        A::Label("_start".into()),
        A::Adrp(R::X(0), Sym::Global(Global::TestState)),
        A::AddLo(R::X(0), R::X(0), Sym::Global(Global::TestState)),
        A::Ret,
    ];
    let err = image(&m, &xs).err().unwrap();
    assert_eq!(err, "no address for Global(TestState)");
}

#[test]
fn an_address_of_a_text_the_module_does_not_have_is_refused() {
    let mut m = small_module();
    m.functions.push(Function {
        name: "extra".into(),
        params: 0,
        slots: 0,
        body: vec![Inst::AddressOf(Reg::A, Data::Text(9999)), Inst::Return],
    });
    assert!(executable(&m).is_err());
}
