//! Opt-in (`GLOSS_OBJDUMP=1`): every arm64 instruction the encoder can make is disassembled
//! by GNU objdump in the arm64 machine and compared with our own text.

#[path = "objdump_arm64/cmp.rs"]
mod cmp;
#[path = "objdump_arm64/sweep.rs"]
mod sweep;

#[test]
fn the_sweep_encodes_and_leaves_out_only_what_the_encoder_refuses() {
    let (xs, rejected) = sweep::sweep();
    let enc = gloss::target::arm64::encode::encode(&xs).expect("the sweep encodes");
    let real = xs
        .iter()
        .filter(|x| {
            !matches!(
                x,
                gloss::target::arm64::inst::A::Label(_) | gloss::target::arm64::inst::A::Comment(_)
            )
        })
        .count();
    assert_eq!(enc.words.len(), real);
    assert!(rejected > 0, "the sweep tries forms the encoder refuses");
}
