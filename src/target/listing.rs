//! A target-neutral listing of the code: routines of line markers, labels and instructions.
//! The helpers both targets' listings share are here too.

use crate::ir::Module;

/// The routine's own label `L<name>_<n>` as its number `n`.
pub(crate) fn local(name: &str, label: &str) -> Option<u32> {
    let digits = label
        .strip_prefix('L')?
        .strip_prefix(name)?
        .strip_prefix('_')?;
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok()
}

/// A jump target, printed `.L<n>` when it is the routine's own label. Calls are left alone:
/// they name routines, never a routine's own labels.
pub(crate) fn operand(name: &str, label: &str) -> String {
    match local(name, label) {
        Some(n) => format!(".L{n}"),
        None => label.to_string(),
    }
}

/// The listing item for a label inside routine `name`.
pub(crate) fn label_item(name: &str, label: &str) -> Item {
    match local(name, label) {
        Some(n) => Item::Label {
            text: format!(".L{n}"),
            local: Some(n),
        },
        None => Item::Label {
            text: label.to_string(),
            local: None,
        },
    }
}

/// The slots and inputs of the routine `name`: helpers have no IR function, so none.
pub(crate) fn frame_of(m: &Module, name: &str) -> (i64, i64) {
    m.functions
        .iter()
        .find(|f| f.name == name)
        .map_or((0, 0), |f| (i64::from(f.slots), i64::from(f.params)))
}

/// One function or helper and what it assembles to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Routine {
    pub name: String,
    pub items: Vec<Item>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Item {
    /// A `Line` marker: the code after it belongs to source line N.
    Line(u32),
    /// A label; `local` is the IR label number of the function's own label, printed `.L<n>`.
    Label {
        text: String,
        local: Option<u32>,
    },
    Inst {
        text: String,
        refs: Vec<Ref>,
    },
}

/// What an instruction refers to, besides registers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ref {
    Slot(u32),
    Input(u32),
    Text(u32),
    Jump(u32),
    System(&'static str),
    /// A `libSystem` function, by the name it is imported under.
    Import(&'static str),
}

#[cfg(test)]
mod tests {
    use super::{Item, label_item, local, operand};

    #[test]
    fn only_a_routines_own_numbered_labels_are_local() {
        assert_eq!(local("f_a", "Lf_a_3"), Some(3));
        assert_eq!(local("f_a", "Lf_a_b_3"), None);
        assert_eq!(local("f_a", "Lf_a_"), None);
        assert_eq!(local("f_a", "Lf_a3"), None);
        assert_eq!(local("f_a", "Lf_b_3"), None);
    }

    #[test]
    fn a_routines_own_labels_print_as_dot_l_and_others_as_written() {
        assert_eq!(operand("f_a", "Lf_a_3"), ".L3");
        assert_eq!(operand("f_a", "f_b"), "f_b");
        let own = Item::Label {
            text: ".L3".into(),
            local: Some(3),
        };
        assert_eq!(label_item("f_a", "Lf_a_3"), own);
        let other = Item::Label {
            text: "flush".into(),
            local: None,
        };
        assert_eq!(label_item("f_a", "flush"), other);
    }
}
