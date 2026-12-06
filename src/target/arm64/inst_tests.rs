use super::inst::{scaled_byte_offset, scaled_word_offset};

#[test]
fn word_loads_and_stores_are_scaled_for_a_non_negative_multiple_of_eight() {
    for o in [0, 8, 16, 264, 32760] {
        assert!(scaled_word_offset(o), "{o}");
    }
    for o in [-8, -256, 4, 255, 12, 32768, 32761] {
        assert!(!scaled_word_offset(o), "{o}");
    }
}

#[test]
fn byte_loads_and_stores_are_scaled_for_zero_to_4095() {
    for o in [0, 1, 5, 4095] {
        assert!(scaled_byte_offset(o), "{o}");
    }
    for o in [-1, -256, 4096] {
        assert!(!scaled_byte_offset(o), "{o}");
    }
}
