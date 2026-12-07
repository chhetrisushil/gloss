//! The read-only data both `irsim` and the real executable lay out from a module, so they
//! agree byte for byte: the module's texts, the names the descriptors use, then the
//! descriptors (see `Desc` for their layout).

use std::collections::HashMap;

use super::{
    DESC_LIST, DESC_MAYBE, DESC_NUMBER, DESC_RECORD, DESC_TEXT, DESC_TRUTH, Desc, IMMORTAL, Module,
};

/// The read-only bytes and where each text and descriptor starts in them.
pub struct Rodata {
    pub bytes: Vec<u8>,
    /// Offsets of `Module::texts`, by index.
    pub texts: Vec<usize>,
    /// Offsets of `Module::descs`, by index.
    pub descs: Vec<usize>,
    /// The byte offset of every 8-byte word that holds an absolute address (`base` plus an
    /// offset), in ascending order. A loader that places the data elsewhere slides these.
    pub pointers: Vec<usize>,
}

fn push_word(bytes: &mut Vec<u8>, word: u64) {
    bytes.extend_from_slice(&word.to_le_bytes());
}

/// The size in bytes of a descriptor.
fn desc_size(d: &Desc) -> usize {
    match d {
        Desc::Number | Desc::Text | Desc::Truth => 8,
        Desc::Record { fields, .. } => 8 * (3 + 2 * fields.len()),
        Desc::List(_) => 16,
        Desc::Maybe(_) => 24,
    }
}

/// A record descriptor's name is its key, which tells records of the same name in two files
/// apart (`PATH/NAME` outside the main file); a program's output shows the name as written in
/// its own file (R15). Names never contain `/`, so the name is what follows the last one.
fn display_name(key: &str) -> &str {
    key.rsplit('/').next().unwrap_or(key)
}

/// The inner type of a `Maybe` as Gloss writes it. A maybe never holds a maybe, and a record
/// is named, so the walk ends.
fn type_name(m: &Module, i: u32) -> String {
    match &m.descs[i as usize] {
        Desc::Number => "number".into(),
        Desc::Text => "text".into(),
        Desc::Truth => "truth".into(),
        Desc::Record { name, .. } => display_name(name).to_string(),
        Desc::List(item) => format!("list of {}", type_name(m, *item)),
        // `or nothing` covers a whole type, so a maybe is never inside another maybe or a list
        // (the checker's `Ty::Maybe` holds an item type, and `list of` takes none).
        Desc::Maybe(_) => {
            unreachable!("a maybe never holds a maybe, and a list has no maybe items")
        }
    }
}

/// Lays out `m`'s read-only data to be loaded at address `base`.
pub fn rodata(m: &Module, base: u64) -> Rodata {
    let mut bytes = Vec::new();
    let mut at: HashMap<Vec<u8>, usize> = HashMap::new();
    let add_text = |bytes: &mut Vec<u8>, text: &[u8]| -> usize {
        // The header's count is `IMMORTAL` and its size field 0; the text's address is `len`'s.
        push_word(bytes, IMMORTAL as u64);
        let start = bytes.len();
        push_word(bytes, text.len() as u64);
        bytes.extend_from_slice(text);
        bytes.resize(bytes.len().next_multiple_of(8), 0);
        start
    };
    let mut texts = Vec::new();
    for text in &m.texts {
        let start = add_text(&mut bytes, text);
        at.entry(text.clone()).or_insert(start);
        texts.push(start);
    }
    for d in &m.descs {
        if let Desc::Record { name, fields } = d {
            let shown = std::iter::once(display_name(name));
            for n in shown.chain(fields.iter().map(|(n, _)| n.as_str())) {
                if !at.contains_key(n.as_bytes()) {
                    let start = add_text(&mut bytes, n.as_bytes());
                    at.insert(n.as_bytes().to_vec(), start);
                }
            }
        }
    }
    for d in &m.descs {
        if let Desc::Maybe(inner) = d {
            let name = type_name(m, *inner);
            if !at.contains_key(name.as_bytes()) {
                let start = add_text(&mut bytes, name.as_bytes());
                at.insert(name.into_bytes(), start);
            }
        }
    }
    let mut descs = Vec::new();
    let mut next = bytes.len();
    for d in &m.descs {
        descs.push(next);
        next += desc_size(d);
    }
    let mut pointers = Vec::new();
    // Writes the absolute address of the byte at `offset`, and records where the word is.
    let mut address = |bytes: &mut Vec<u8>, offset: usize| {
        pointers.push(bytes.len());
        push_word(bytes, base + offset as u64);
    };
    for d in &m.descs {
        match d {
            Desc::Number => push_word(&mut bytes, u64::from(DESC_NUMBER)),
            Desc::Text => push_word(&mut bytes, u64::from(DESC_TEXT)),
            Desc::Truth => push_word(&mut bytes, u64::from(DESC_TRUTH)),
            Desc::Record { name, fields } => {
                push_word(&mut bytes, u64::from(DESC_RECORD));
                address(&mut bytes, at[display_name(name).as_bytes()]);
                push_word(&mut bytes, fields.len() as u64);
                for (field, desc) in fields {
                    address(&mut bytes, at[field.as_bytes()]);
                    address(&mut bytes, descs[*desc as usize]);
                }
            }
            Desc::List(item) => {
                push_word(&mut bytes, u64::from(DESC_LIST));
                address(&mut bytes, descs[*item as usize]);
            }
            Desc::Maybe(inner) => {
                push_word(&mut bytes, u64::from(DESC_MAYBE));
                address(&mut bytes, descs[*inner as usize]);
                address(&mut bytes, at[type_name(m, *inner).as_bytes()]);
            }
        }
    }
    Rodata {
        bytes,
        texts,
        descs,
        pointers,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn word(r: &Rodata, offset: usize) -> u64 {
        u64::from_le_bytes(r.bytes[offset..offset + 8].try_into().unwrap())
    }

    #[test]
    fn a_record_descriptor_names_its_texts_and_field_descriptors() {
        let mut m = Module::default();
        m.text(b"amount");
        let number = m.desc(Desc::Number);
        let text = m.desc(Desc::Text);
        let record = m.desc(Desc::Record {
            name: "E".into(),
            fields: vec![("name".into(), text), ("amount".into(), number)],
        });
        let list = m.desc(Desc::List(record));
        let r = rodata(&m, 0x1000);
        let at = |offset: usize| 0x1000 + offset as u64;
        // `amount` is reused; `E` and `name` follow it.
        assert_eq!(r.texts, vec![8]);
        let (e, name) = (32, 56);
        assert_eq!(word(&r, e), 1);
        assert_eq!(&r.bytes[e + 8..e + 9], b"E");
        assert_eq!(&r.bytes[name + 8..name + 12], b"name");
        let d = r.descs[record as usize];
        assert_eq!(word(&r, d), 3);
        assert_eq!(word(&r, d + 8), at(e));
        assert_eq!(word(&r, d + 16), 2);
        assert_eq!(word(&r, d + 24), at(name));
        assert_eq!(word(&r, d + 32), at(r.descs[text as usize]));
        assert_eq!(word(&r, d + 40), at(8));
        assert_eq!(word(&r, d + 48), at(r.descs[number as usize]));
        let l = r.descs[list as usize];
        assert_eq!((word(&r, l), word(&r, l + 8)), (4, at(d)));
        assert_eq!(r.bytes.len(), l + 16);
    }

    #[test]
    fn rodata_lists_every_absolute_word() {
        let mut m = Module::default();
        m.text(b"hello");
        let number = m.desc(Desc::Number);
        let text = m.desc(Desc::Text);
        let record = m.desc(Desc::Record {
            name: "Item".into(),
            fields: vec![
                ("name".into(), text),
                ("count".into(), number),
                ("again".into(), text),
            ],
        });
        m.desc(Desc::List(record));
        m.desc(Desc::Maybe(record));
        // Far above every word that is not an address (kind tags, counts, the immortal count
        // 0xFFFF_FFFF, lengths), so a word in the range is an address and nothing else.
        let base = 1 << 40;
        let r = rodata(&m, base);
        let len = r.bytes.len() as u64;
        let absolute = |w: u64| (base..base + len).contains(&w);
        for &p in &r.pointers {
            assert!(absolute(word(&r, p)), "listed offset {p} holds no address");
        }
        // Every 8-byte word from the first descriptor on: a listed one holds an address, and
        // an unlisted one holds none (a kind tag or a count is small).
        let first = r.descs[number as usize];
        for at in (first..r.bytes.len()).step_by(8) {
            assert_eq!(
                r.pointers.contains(&at),
                absolute(word(&r, at)),
                "word at {at}"
            );
        }
        // Record 3 + 3 * 2, list 1, maybe 2.
        assert_eq!(r.pointers.len(), 1 + 6 + 1 + 2);
    }

    #[test]
    fn a_text_constant_is_immortal() {
        let mut m = Module::default();
        m.text(b"hello");
        m.text(b"");
        let number = m.desc(Desc::Number);
        let record = m.desc(Desc::Record {
            name: "E".into(),
            fields: vec![("name".into(), number)],
        });
        let maybe = m.desc(Desc::Maybe(number));
        let r = rodata(&m, 0x1000);
        let mut names: Vec<usize> = r.texts.clone();
        let d = r.descs[record as usize];
        let maybe_name = word(&r, r.descs[maybe as usize] + 16);
        let named = [word(&r, d + 8), word(&r, d + 24), maybe_name];
        names.extend(named.map(|a| a as usize - 0x1000));
        for at in names {
            // `[count IMMORTAL, size 0][len][bytes]`, and the address points at `len`.
            assert_eq!(word(&r, at - 8), 0xFFFF_FFFF);
        }
        assert_eq!(word(&r, r.texts[0]), 5);
        assert_eq!(&r.bytes[r.texts[0] + 8..r.texts[0] + 13], b"hello");
        assert_eq!(word(&r, r.texts[1]), 0);
    }

    #[test]
    fn maybe_descriptors_are_laid_out() {
        let mut m = Module::default();
        let number = m.desc(Desc::Number);
        let list = m.desc(Desc::List(number));
        let (a, b) = (m.desc(Desc::Maybe(number)), m.desc(Desc::Maybe(list)));
        let r = rodata(&m, 0x2000);
        let at = |offset: usize| 0x2000 + offset as u64;
        // The names `number` and `list of number` come first, 24 and 32 bytes with headers.
        let (n, l) = (8, 32);
        assert_eq!(&r.bytes[n + 8..n + 14], b"number");
        assert_eq!(&r.bytes[l + 8..l + 22], b"list of number");
        for (d, inner, name) in [(a, number, n), (b, list, l)] {
            let at_d = r.descs[d as usize];
            assert_eq!(word(&r, at_d), 5);
            assert_eq!(word(&r, at_d + 8), at(r.descs[inner as usize]));
            assert_eq!(word(&r, at_d + 16), at(name));
        }
        assert_eq!(r.bytes.len(), r.descs[b as usize] + 24);
    }

    #[test]
    fn a_record_before_its_field_descriptors_still_points_at_them() {
        let m = Module {
            descs: vec![
                Desc::List(1),
                Desc::Record {
                    name: "R".into(),
                    fields: vec![("a".into(), 2), ("b".into(), 3)],
                },
                Desc::Truth,
                Desc::Text,
            ],
            ..Module::default()
        };
        let base = 0x4000;
        let r = rodata(&m, base);
        let at = |i: usize| base + r.descs[i] as u64;
        // The names `R`, `a` and `b` come first, 24 bytes each with their headers; then the
        // descriptors in order.
        assert_eq!(r.descs, vec![72, 88, 88 + 56, 88 + 64]);
        let (list, rec) = (r.descs[0], r.descs[1]);
        assert_eq!((word(&r, list), word(&r, list + 8)), (4, at(1)));
        let want = [3, base + 8, 2, base + 32, at(2), base + 56, at(3)];
        for (i, w) in want.iter().enumerate() {
            assert_eq!(word(&r, rec + 8 * i), *w, "word {i}");
        }
        assert_eq!((word(&r, r.descs[2]), word(&r, r.descs[3])), (2, 1));
        assert_eq!(r.bytes.len(), r.descs[3] + 8);
    }
}
