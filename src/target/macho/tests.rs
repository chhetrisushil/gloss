use super::*;

#[test]
fn layout_puts_each_piece_on_the_page_after_the_last() {
    // 0x48 bytes of code, 0x30 of rodata, 18 imports, 0x100 of data: B13 by hand.
    let l = layout(0x48, 0x30, 18, 0x100);
    assert_eq!(l.code_address, 0x1_0000_4000);
    assert_eq!(l.got_address, 0x1_0000_8000);
    assert_eq!(l.rodata_address, 0x1_0000_8090);
    assert_eq!(l.data_address, 0x1_0000_c000);
    // A larger code and rodata move everything after them.
    let l = layout(0x4001, 0x4000, 18, 0x4001);
    assert_eq!(l.got_address, 0x1_0000_c000);
    assert_eq!(l.rodata_address, 0x1_0000_c090);
    assert_eq!(l.data_address, 0x1_0001_4000);
}
