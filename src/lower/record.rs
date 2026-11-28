//! Lowering records: building, reading a field and showing. A record is a block of one 8-byte
//! slot per field, in declaration order.
use super::Lowerer;
use crate::ast::Expr;
use crate::ast::program::RecordDecl;
use crate::ast::stmt::Target;
use crate::check::Ty;
use crate::diag::Diagnostic;
use crate::ir::{Data, Desc, Inst, Reg};

/// What a `set` or verb changes: a variable's slot, or one field of the record in it.
#[allow(dead_code)] // Replaced by `place`; removed in the next change.
pub struct Place {
    pub slot: u32,
    pub field: Option<i32>,
}

impl<'a> Lowerer<'a> {
    fn record_decl(&self, name: &str) -> &'a RecordDecl {
        let program = self.program;
        let found = program.records().find(|r| r.name == name);
        found.expect("the checker knows every record")
    }

    /// The offset of `field` in a `record` block.
    pub fn field_offset(&self, record: &str, field: &str) -> i32 {
        let index = self
            .record_decl(record)
            .fields()
            .position(|f| f.name == field);
        8 * index.expect("the checker knows every field") as i32
    }

    /// The name of the record type of `e`, when it has one.
    pub fn record_type(&self, e: &Expr) -> Option<&'a str> {
        match self.types.expr_types.get(e.id.0 as usize) {
            Some(Some(Ty::Record(name))) => Some(self.record_decl(name).name.as_str()),
            _ => None,
        }
    }

    /// The type of `field` of record `record`.
    pub fn field_ty(&self, record: &str, field: &str) -> Ty {
        let found = self.record_decl(record).fields().find(|f| f.name == field);
        crate::check::expr::ty_of(&found.expect("the checker knows every field").ty)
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
            let reserved = open.1;
            let index = reserved.unwrap_or_else(|| self.module.reserve_desc());
            self.describing
                .iter_mut()
                .find(|(n, _)| n == name)
                .unwrap()
                .1 = Some(index);
            return index;
        }
        self.describing.push((name.to_string(), None));
        let mut fields = Vec::new();
        for f in self.record_decl(name).fields() {
            let ty = crate::check::expr::ty_of(&f.ty);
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
        record: &str,
        fields: &[(String, Expr)],
    ) -> Result<(), Diagnostic> {
        let block = self.new_temp();
        let size = 8 * self.record_decl(record).fields().count();
        self.emit(Inst::Const(Reg::A, size as i64));
        self.emit(Inst::Push(Reg::A));
        self.emit(Inst::Const(Reg::A, i64::from(self.line)));
        self.emit(Inst::Push(Reg::A));
        self.call("alloc");
        self.emit(Inst::StoreSlot(block, Reg::A));
        for (field, value) in fields {
            self.expr(value)?;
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
        self.expr(of)?;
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

    /// The place `target` names: a variable, or a field of a record variable.
    #[allow(dead_code)] // Replaced by `place`; removed in the next change.
    pub fn field_place(&self, target: &Target) -> Option<Place> {
        match target {
            Target::Var(name) => Some(Place {
                slot: self.slots[name],
                field: None,
            }),
            Target::Field { field, of } => {
                let Target::Var(name) = &**of else {
                    return None;
                };
                let Some(Ty::Record(record)) = self.vars.get(name) else {
                    return None;
                };
                Some(Place {
                    slot: self.slots[name],
                    field: Some(self.field_offset(record, field)),
                })
            }
            Target::Item { .. } => None,
        }
    }

    /// Stores the value in `a` into `place`.
    #[allow(dead_code)] // Replaced by `place`; removed in the next change.
    pub fn store_place(&mut self, place: &Place) {
        let Some(offset) = place.field else {
            self.emit(Inst::StoreSlot(place.slot, Reg::A));
            return;
        };
        self.emit(Inst::Move {
            to: Reg::B,
            from: Reg::A,
        });
        self.emit(Inst::LoadSlot(Reg::A, place.slot));
        self.emit(Inst::Store {
            base: Reg::A,
            offset,
            from: Reg::B,
        });
    }
}

#[cfg(test)]
mod tests {
    use crate::check::check;
    use crate::ir::{Desc, Module};
    use crate::lower::{Mode, lower_ungated};
    use crate::source::Source;

    fn lowered(text: &str) -> Module {
        let src = Source::new(text);
        let program = crate::parse_source(&src).expect("parses");
        let types = check(&program, &src).types.expect("checks clean");
        lower_ungated(&program, &types, &src, Mode::Real).expect("lowers")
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
    }
}
