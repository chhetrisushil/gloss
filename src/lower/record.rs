//! Lowering records: building, reading a field and showing. A record is a block of one 8-byte
//! slot per field, in declaration order.
use super::{Context, Lowerer};
use crate::ast::program::RecordDecl;
use crate::ast::{Expr, ItemType, PlainType, Type};
use crate::check::Ty;
use crate::diag::Diagnostic;
use crate::ir::{Data, Desc, Inst, Reg};
use crate::program::key;

impl Context<'_> {
    /// The key of the record `name` written in file `unit` with `file` after it or not.
    pub fn record_key(&self, unit: usize, name: &str, file: Option<&str>) -> String {
        key(self.units[self.unit_from(unit, file)].path.as_deref(), name)
    }

    /// The type of a declared type written in file `unit`, its records by key.
    pub fn ty(&self, unit: usize, t: &Type) -> Ty {
        let item = self.item_ty(unit, &t.item);
        if t.or_nothing {
            Ty::Maybe(Box::new(item))
        } else {
            item
        }
    }

    fn item_ty(&self, unit: usize, t: &ItemType) -> Ty {
        match t {
            ItemType::Plain(PlainType::Number) => Ty::Number,
            ItemType::Plain(PlainType::Text) => Ty::Text,
            ItemType::Plain(PlainType::Truth) => Ty::Truth,
            ItemType::Record(name, file) => {
                Ty::Record(self.record_key(unit, name, file.as_deref()))
            }
            ItemType::List(inner) => Ty::List(Box::new(self.item_ty(unit, inner))),
        }
    }
}

impl<'a> Lowerer<'a> {
    /// The record with key `wanted`, and the file it is declared in.
    fn record_decl(&self, wanted: &str) -> (usize, &'a RecordDecl) {
        let units = self.cx.units;
        let found = units.iter().enumerate().find_map(|(u, unit)| {
            let path = unit.path.as_deref();
            let record = unit
                .program
                .records()
                .find(|r| key(path, &r.name) == wanted);
            record.map(|r| (u, r))
        });
        found.expect("the checker knows every record")
    }

    /// The offset of `field` in a `record` block.
    pub fn field_offset(&self, record: &str, field: &str) -> i32 {
        let index = self
            .record_decl(record)
            .1
            .fields()
            .position(|f| f.name == field);
        8 * index.expect("the checker knows every field") as i32
    }

    /// The key of the record type of `e`, when it has one.
    pub fn record_type(&self, e: &Expr) -> Option<&'a str> {
        let types: &'a crate::check::TypeInfo = self.types;
        match types.expr_types.get(e.id.0 as usize) {
            Some(Some(Ty::Record(name))) => Some(name.as_str()),
            _ => None,
        }
    }

    /// The type of `field` of record `record`.
    pub fn field_ty(&self, record: &str, field: &str) -> Ty {
        let (unit, decl) = self.record_decl(record);
        let found = decl.fields().find(|f| f.name == field);
        self.cx
            .ty(unit, &found.expect("the checker knows every field").ty)
    }

    /// The descriptor of the record `name`, interned with its fields' descriptors. A record
    /// that holds itself reaches this again while its fields are described; that inner call
    /// reserves the index, which the outer call fills once the fields are known. A record
    /// that does not is interned after its fields, as before.
    pub fn record_desc(&mut self, name: &str) -> u32 {
        let done = |d: &Desc| matches!(d, Desc::Record { name: n, .. } if n == name);
        if let Some(index) = self.module.descs.iter().position(done) {
            return index as u32;
        }
        if let Some(open) = self.describing.iter_mut().find(|(n, _)| n == name) {
            return *open.1.get_or_insert_with(|| self.module.reserve_desc());
        }
        self.describing.push((name.to_string(), None));
        let mut fields = Vec::new();
        let (unit, decl) = self.record_decl(name);
        for f in decl.fields() {
            let ty = self.cx.ty(unit, &f.ty);
            fields.push((f.name.clone(), self.type_desc(&ty)));
        }
        let desc = Desc::Record {
            name: name.to_string(),
            fields,
        };
        let (_, reserved) = self.describing.pop().expect("pushed above");
        match reserved {
            Some(index) => {
                self.module.set_desc(index, desc);
                index
            }
            None => self.module.desc(desc),
        }
    }

    /// `Record with f v, …`: allocates the block, then stores each value, in the order written.
    pub fn build_record(
        &mut self,
        (record, file): (&str, Option<&str>),
        fields: &[(String, Expr)],
    ) -> Result<(), Diagnostic> {
        let record = &self.cx.record_key(self.cx.unit, record, file);
        let block = self.new_temp();
        let size = 8 * self.record_decl(record).1.fields().count();
        self.emit(Inst::Const(Reg::A, size as i64));
        self.emit(Inst::Push(Reg::A));
        self.emit(Inst::Const(Reg::A, i64::from(self.line)));
        self.emit(Inst::Push(Reg::A));
        self.call("alloc");
        self.emit(Inst::StoreSlot(block, Reg::A));
        for (field, value) in fields {
            self.own(value)?;
            self.emit(Inst::Move {
                to: Reg::B,
                from: Reg::A,
            });
            self.emit(Inst::LoadSlot(Reg::A, block));
            self.emit(Inst::Store {
                base: Reg::A,
                offset: self.field_offset(record, field),
                from: Reg::B,
            });
        }
        self.emit(Inst::LoadSlot(Reg::A, block));
        Ok(())
    }

    /// `field of record`.
    pub fn field_of(&mut self, field: &str, of: &Expr) -> Result<(), Diagnostic> {
        let record = self
            .record_type(of)
            .expect("the checker knows a record here");
        self.read(of)?;
        let offset = self.field_offset(record, field);
        self.emit(Inst::Load {
            to: Reg::A,
            base: Reg::A,
            offset,
        });
        Ok(())
    }

    /// Shows the record in `a`.
    pub fn show_record(&mut self, record: &str) {
        let desc = self.record_desc(record);
        self.emit(Inst::Push(Reg::A));
        self.emit(Inst::AddressOf(Reg::A, Data::Desc(desc)));
        self.emit(Inst::Push(Reg::A));
        self.emit(Inst::Const(Reg::A, i64::from(self.line)));
        self.emit(Inst::Push(Reg::A));
        self.call("show_value");
    }
}

#[cfg(test)]
mod tests {
    use crate::check::check;
    use crate::ir::{Desc, Module, function_text};
    use crate::lower::lower;
    use crate::source::Source;

    fn lowered(text: &str) -> Module {
        let src = Source::new(text);
        let program = crate::parse_source(&src).expect("parses");
        let types = check(&program, &src).types.expect("checks clean");
        lower(&program, &types, &src).expect("lowers")
    }

    const CELL: &str = "record Cell\n  value as number\n  next as Cell or nothing\nfeature show_it\n  needs c as Cell\n  show c\n\nfeature start\n  show 1\n";

    #[test]
    fn a_record_that_holds_itself_has_one_descriptor() {
        // Without the reserved index, this recursion never ends: run it on a small stack.
        let build = std::thread::Builder::new()
            .stack_size(256 * 1024)
            .spawn(|| lowered(CELL))
            .unwrap();
        let m = build
            .join()
            .expect("the build finishes without overflowing");
        let cell = m
            .descs
            .iter()
            .position(|d| matches!(d, Desc::Record { .. }));
        let cell = cell.expect("a Cell descriptor") as u32;
        let maybe = m.descs.iter().position(|d| *d == Desc::Maybe(cell));
        let maybe = maybe.expect("a maybe of Cell") as u32;
        let number = m.descs.iter().position(|d| *d == Desc::Number).unwrap() as u32;
        assert_eq!(
            m.descs[cell as usize],
            Desc::Record {
                name: "Cell".into(),
                fields: vec![("value".into(), number), ("next".into(), maybe)],
            }
        );
        let records = m.descs.iter().filter(|d| matches!(d, Desc::Record { .. }));
        assert_eq!(records.count(), 1);
    }

    #[test]
    fn v0_descriptors_are_unchanged() {
        let text = "record E\n  name as text\n  amount as number\nfeature start\n  set e to E with name \"a\", amount 1\n  show e\n";
        let m = lowered(text);
        // The fields come before the record, as before.
        let fields = vec![("name".into(), 0), ("amount".into(), 1)];
        let want = [
            Desc::Text,
            Desc::Number,
            Desc::Record {
                name: "E".into(),
                fields,
            },
        ];
        assert_eq!(m.descs, want);
        // The instructions that build and show the record name those descriptor indices
        // (`desc 2` is the record), not just the descriptors' order.
        let start = m.functions.iter().find(|f| f.name == "f_start").unwrap();
        assert_eq!(
            function_text(start),
            concat!(
                "function f_start, 0 params, 2 slots\n",
                "  enter 2\n",
                "line 5\n",
                "  a = 16\n",
                "  push a\n",
                "  a = 5\n",
                "  push a\n",
                "  call alloc\n",
                "  slot 2 = a\n",
                "  a = address of text 0\n",
                "  b = a\n",
                "  a = slot 2\n",
                "  [a] = b\n",
                "  a = 10000\n",
                "  b = a\n",
                "  a = slot 2\n",
                "  [a + 8] = b\n",
                "  a = slot 2\n",
                "  b = a\n",
                "  a = slot 1\n",
                "  slot 1 = b\n",
                "  push a\n",
                "  a = address of desc 2\n",
                "  push a\n",
                "  a = 5\n",
                "  push a\n",
                "  call release\n",
                "line 6\n",
                "  a = slot 1\n",
                "  push a\n",
                "  a = address of desc 2\n",
                "  push a\n",
                "  a = 6\n",
                "  push a\n",
                "  call show_value\n",
                "  a = address of text 1\n",
                "  push a\n",
                "  call out_text\n",
                "line 4\n",
                "  a = slot 1\n",
                "  push a\n",
                "  a = address of desc 2\n",
                "  push a\n",
                "  a = 4\n",
                "  push a\n",
                "  call release\n",
                "  return\n",
            )
        );
    }

    /// The records of `m` by name, with their descriptor index.
    fn records(m: &Module) -> Vec<(&str, u32)> {
        let mut found = Vec::new();
        for (i, d) in m.descs.iter().enumerate() {
            if let Desc::Record { name, .. } = d {
                found.push((name.as_str(), i as u32));
            }
        }
        found
    }

    fn index_of(m: &Module, d: &Desc) -> u32 {
        m.descs.iter().position(|x| x == d).expect("interned") as u32
    }

    #[test]
    fn two_records_that_hold_each_other_have_one_descriptor_each() {
        let text = "record A\n  b as B or nothing\nrecord B\n  a as A or nothing\nfeature show_it\n  needs a as A\n  show a\n\nfeature start\n  show 1\n";
        let build = std::thread::Builder::new()
            .stack_size(256 * 1024)
            .spawn(|| lowered(text))
            .unwrap();
        let m = build.join().expect("the build finishes");
        let found = records(&m);
        assert_eq!(found.len(), 2, "{found:?}");
        let at = |name: &str| found.iter().find(|r| r.0 == name).unwrap().1;
        let (a, b) = (at("A"), at("B"));
        assert_eq!(
            m.descs[a as usize],
            Desc::Record {
                name: "A".into(),
                fields: vec![("b".into(), index_of(&m, &Desc::Maybe(b)))],
            }
        );
        assert_eq!(
            m.descs[b as usize],
            Desc::Record {
                name: "B".into(),
                fields: vec![("a".into(), index_of(&m, &Desc::Maybe(a)))],
            }
        );
    }

    #[test]
    fn a_record_holding_a_list_of_itself_has_one_descriptor() {
        let text = "record Node\n  children as list of Node\nfeature show_it\n  needs n as Node\n  show n\n\nfeature start\n  show 1\n";
        let m = lowered(text);
        let found = records(&m);
        assert_eq!(found.len(), 1, "{found:?}");
        let node = found[0].1;
        assert_eq!(
            m.descs[node as usize],
            Desc::Record {
                name: "Node".into(),
                fields: vec![("children".into(), index_of(&m, &Desc::List(node)))],
            }
        );
    }

    #[test]
    fn equal_list_and_maybe_descriptors_are_interned_once() {
        let text = "record P\n  a as list of number\n  b as list of number\n  c as number or nothing\n  d as number or nothing\nfeature show_it\n  needs p as P\n  show p\n\nfeature start\n  show 1\n";
        let m = lowered(text);
        let number = index_of(&m, &Desc::Number);
        let list = index_of(&m, &Desc::List(number));
        let maybe = index_of(&m, &Desc::Maybe(number));
        let count = |d: Desc| m.descs.iter().filter(|x| **x == d).count();
        assert_eq!(count(Desc::List(number)), 1);
        assert_eq!(count(Desc::Maybe(number)), 1);
        let found = records(&m);
        assert_eq!(found.len(), 1, "{found:?}");
        let fields = ["a", "b", "c", "d"].map(String::from);
        let kinds = [list, list, maybe, maybe];
        assert_eq!(
            m.descs[found[0].1 as usize],
            Desc::Record {
                name: "P".into(),
                fields: fields.into_iter().zip(kinds).collect(),
            }
        );
    }
}
