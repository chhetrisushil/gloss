//! Lowering a path (a change target) to the address of its slot (D71).
use super::trace::Cell;
use super::{Lowerer, Mode};
use crate::ast::Expr;
use crate::ast::stmt::Target;
use crate::check::Ty;
use crate::check::rules::target_text;
use crate::diag::Diagnostic;
use crate::ir::{Inst, Reg};

/// Where a target's slot is: a frame slot, a table (its list is in the globals), or memory,
/// with the slot's address in `a`.
pub enum Place {
    Slot(u32),
    Table(usize),
    Memory,
}

impl Lowerer<'_> {
    /// The place `target` names. A longer path loads its root and follows every step but the
    /// last, leaving the address of the last step's slot in `a`. A checked step needs no test
    /// for `nothing`: the checker has proved it is not. Also gives the slot that holds the whole
    /// item number of the last item step on the path, which a trace build's `set` event reads.
    pub(super) fn place(&mut self, target: &Target) -> Result<(Place, Option<u32>), Diagnostic> {
        // Every position on the path is worked out, root first, before a container is loaded:
        // a call in one may replace a table on the path, and nothing loaded may be left freed.
        let mut at = target;
        let mut positions = Vec::new();
        while let Target::Field { of, .. } | Target::Item { of, .. } = at {
            if let Target::Item { position, .. } = at {
                positions.push(&**position);
            }
            at = of;
        }
        positions.reverse();
        self.work_out(positions)?;
        match target {
            Target::Var(name) if self.table_index(name).is_some() => {
                Ok((Place::Table(self.table_index(name).expect("a table")), None))
            }
            Target::InFile { name, file } => {
                let index = self.cx.table_slot_of(name, Some(file));
                Ok((
                    Place::Table(index.expect("the checker found the table")),
                    None,
                ))
            }
            // A change through a loop variable goes through the walked path, each step made
            // unique, to the current item's slot (P11).
            Target::Var(name) if self.walks.contains_key(name) => {
                let walk = self.walks[name].clone();
                // The walk's own item steps are not on the target's text.
                let items = self.path_items.len();
                self.load_target(&walk.path)?;
                self.path_items.truncate(items);
                self.walk_slot(name, &walk);
                Ok((Place::Memory, None))
            }
            Target::Var(name) if self.temp_roots.contains_key(name) => {
                Ok((Place::Slot(self.temp_roots[name].0), None))
            }
            Target::Var(name) => Ok((Place::Slot(self.slots[name]), None)),
            Target::Field { field, of } => {
                let index = self.load_target(of)?;
                let Ty::Record(record) = self.step_ty(of) else {
                    unreachable!("the checker knows a record here");
                };
                let offset = self.field_offset(&record, field);
                self.emit(Inst::AddImm(Reg::A, offset));
                Ok((Place::Memory, index))
            }
            Target::Item { position, of } => {
                self.load_target(of)?;
                let list = self.new_temp();
                self.emit(Inst::StoreSlot(list, Reg::A));
                let index = self.item_address(list, &target_text(of), position)?;
                self.path_items.push(index);
                Ok((Place::Memory, Some(index)))
            }
        }
    }

    /// Puts the record or list `target` names in `a`, made unique first (P10): it is a block a
    /// change goes through (a step of a path) or adds to (`append`), so a copy shared with
    /// another name is replaced in its slot by one of its own, and the other keeps the old. A
    /// frame slot has no address, so `unique_block` is given its block and the copy is stored
    /// back; any other slot is given to `unique`. Gives the item slot `place` does.
    pub(super) fn load_target(&mut self, target: &Target) -> Result<Option<u32>, Diagnostic> {
        let (place, index) = self.place(target)?;
        let ty = self.declared_ty(target);
        match place {
            Place::Slot(slot) => {
                self.emit(Inst::LoadSlot(Reg::A, slot));
                self.unique(&ty, "unique_block");
                self.emit(Inst::StoreSlot(slot, Reg::A));
            }
            Place::Table(table) => {
                self.table_slot(table);
                self.unique(&ty, "unique");
            }
            Place::Memory => self.unique(&ty, "unique"),
        }
        Ok(index)
    }

    /// The type of `target`, with a `nothing` option removed: what a step goes through.
    fn step_ty(&self, target: &Target) -> Ty {
        match self.declared_ty(target) {
            Ty::Maybe(inner) => *inner,
            other => other,
        }
    }

    /// The type `target` was declared with, a `nothing` option included. Lowering decides how
    /// a slot is held from this, not from `narrowed`: a target is not an expression (R15).
    pub(super) fn declared_ty(&self, target: &Target) -> Ty {
        match target {
            Target::Var(name) if self.temp_roots.contains_key(name) => {
                self.temp_roots[name].1.clone()
            }
            Target::Var(name) => match self.vars.get(name) {
                Some(ty) => ty.clone(),
                None => {
                    let index = self.table_index(name).expect("the checker knows the name");
                    self.cx.table_rows_ty(index)
                }
            },
            Target::Field { field, of } => {
                let Ty::Record(record) = self.step_ty(of) else {
                    unreachable!("the checker knows a record here");
                };
                self.field_ty(&record, field)
            }
            Target::InFile { name, file } => {
                let index = self.cx.table_slot_of(name, Some(file));
                self.cx
                    .table_rows_ty(index.expect("the checker found the table"))
            }
            Target::Item { of, .. } => match self.step_ty(of) {
                Ty::List(item) => *item,
                _ => unreachable!("the checker knows a list here"),
            },
        }
    }

    /// `set target to value`, for a target below a variable: the value is worked out first
    /// (D44), so a call in it runs before the path is followed.
    pub fn set_path(&mut self, target: &Target, value: &Expr) -> Result<(), Diagnostic> {
        let held = self.new_temp();
        self.own(value)?;
        self.emit(Inst::StoreSlot(held, Reg::A));
        self.path_items.clear();
        let (_, index) = self.place(target)?;
        let steps = std::mem::take(&mut self.path_items);
        if self.mode == Mode::Trace {
            let at = self.new_temp();
            self.emit(Inst::StoreSlot(at, Reg::A));
            self.emit(Inst::LoadSlot(Reg::A, held));
            // The declared type, so a `T or nothing` slot's box or 0 is written as such.
            let ty = self.declared_ty(target);
            let name = self.root_shown(target);
            self.cell_set_event(&Cell::of((target, name), (index, steps), at), &ty);
            self.emit(Inst::LoadSlot(Reg::B, at));
        } else {
            self.emit(Inst::Move {
                to: Reg::B,
                from: Reg::A,
            });
        }
        // P7: the old value is loaded, the new one stored, then the old one released. A number
        // or truth slot holds no block.
        let scalar = matches!(self.declared_ty(target), Ty::Number | Ty::Truth);
        let old = if scalar { 0 } else { self.new_temp() };
        if !scalar {
            self.emit(Inst::Load {
                to: Reg::A,
                base: Reg::B,
                offset: 0,
            });
            self.emit(Inst::StoreSlot(old, Reg::A));
        }
        self.emit(Inst::LoadSlot(Reg::A, held));
        self.emit(Inst::Store {
            base: Reg::B,
            offset: 0,
            from: Reg::A,
        });
        if !scalar {
            self.emit(Inst::LoadSlot(Reg::A, old));
            self.release_old(target);
        }
        Ok(())
    }
}

/// Whether `target` is a field of a variable, an item of a list or a field of an item: the
/// only paths v0 has, which a trace build's `set` event names by `item` and `field`; any other
/// is named by its `target`.
pub(super) fn is_v0_shape(target: &Target) -> bool {
    match target {
        Target::Var(_) | Target::InFile { .. } => false,
        Target::Field { of, .. } => match &**of {
            Target::Var(_) => true,
            Target::Item { of, .. } => matches!(**of, Target::Var(_)),
            Target::Field { .. } | Target::InFile { .. } => false,
        },
        Target::Item { of, .. } => matches!(**of, Target::Var(_)),
    }
}

#[cfg(test)]
mod tests {
    use crate::irsim::run_source;

    fn shown(text: &str) -> String {
        let o = run_source(text, b"");
        assert_eq!(o.status, 0, "{}", String::from_utf8_lossy(&o.stderr));
        String::from_utf8(o.stdout).unwrap()
    }

    #[test]
    fn set_deep_in_a_grid() {
        let text = "feature start\n  set grid to list of (list of 1, 2, 3), (list of 4, 5, 6)\n  \
                    set item 2 of item 1 of grid to 9\n  show grid\n";
        assert_eq!(
            shown(text),
            "list of (list of 1, 9, 3), (list of 4, 5, 6)\n"
        );
    }

    #[test]
    fn the_value_is_worked_out_before_the_address() {
        use crate::ir::Inst;
        let text = "feature nine\n  give 9\n\nfeature start\n  set grid to list of (list of 1)\n  \
                    set item 1 of item 1 of grid to nine\n";
        let src = crate::source::Source::new(text);
        let program = crate::parse_source(&src).expect("parses");
        let types = crate::check::check(&program, &src).types.expect("checks");
        let m = crate::lower::lower(&program, &types, &src).expect("lowers");
        let start = m.functions.iter().find(|f| f.name == "f_start").unwrap();
        let at = |want: &dyn Fn(&Inst) -> bool| start.body.iter().position(want).unwrap();
        let call = at(&|i| matches!(i, Inst::Call(n) if n == "f_nine"));
        let whole = at(&|i| matches!(i, Inst::NumWhole));
        assert!(
            call < whole,
            "the call to nine runs before the position is checked"
        );
    }

    #[test]
    fn add_deep_in_records() {
        let text = "record Student\n  name as text\n  marks as number\n\nrecord Class\n  \
                    students as list of Student\n\nfeature start\n  \
                    set class to Class with students (list of (Student with name \"a\", marks 1), \
                    (Student with name \"b\", marks 2))\n  \
                    add 1 to marks of item 2 of students of class\n  \
                    multiply marks of item 2 of students of class by 4\n  \
                    show marks of item 1 of students of class, \" \", marks of item 2 of students of class\n";
        assert_eq!(shown(text), "1 12\n");
    }

    #[test]
    fn every_verb_works_deep_in_a_grid() {
        let text = "feature start\n  set grid to list of (list of 10, 20), (list of 30, 40)\n  \
                    add 1 to item 2 of item 1 of grid\n  subtract 5 from item 1 of item 2 of grid\n  \
                    divide item 2 of item 2 of grid by 8\n  multiply item 1 of item 1 of grid by 2\n  show grid\n";
        assert_eq!(shown(text), "list of (list of 20, 21), (list of 25, 5)\n");
    }

    const SHOWS_HI: &str = "feature hi_one\n  show \"hi\"\n  give 1\n\n";

    #[test]
    fn a_verb_works_out_its_operand_before_the_address() {
        use crate::ir::Inst;
        let text = "feature nine\n  give 9\n\nfeature start\n  set xs to list of 1, 2\n  \
                    add nine to item 2 of xs\n";
        let src = crate::source::Source::new(text);
        let program = crate::parse_source(&src).expect("parses");
        let types = crate::check::check(&program, &src).types.expect("checks");
        let m = crate::lower::lower(&program, &types, &src).expect("lowers");
        let start = m.functions.iter().find(|f| f.name == "f_start").unwrap();
        let at = |want: &dyn Fn(&Inst) -> bool| start.body.iter().position(want).unwrap();
        let call = at(&|i| matches!(i, Inst::Call(n) if n == "f_nine"));
        let whole = at(&|i| matches!(i, Inst::NumWhole));
        assert!(
            call < whole,
            "the call to nine runs before the position is checked"
        );
    }

    #[test]
    fn a_verbs_operand_shows_before_its_position_fails() {
        let text = format!(
            "{SHOWS_HI}feature start\n  set xs to list of 1\n  add hi_one to item 2 of xs\n"
        );
        let o = run_source(&text, b"");
        assert_eq!(String::from_utf8(o.stdout).unwrap(), "hi\n");
        let want = "line 7: failure 2: there is no item 2 in xs; it has 1 item\n";
        assert_eq!(String::from_utf8(o.stderr).unwrap(), want);
    }

    #[test]
    fn setting_a_field_copies_a_list_another_variable_owns() {
        let text = "record Bag\n  nums as list of number\n\nfeature start\n  \
                    set xs to list of 1, 2\n  set b to Bag with nums (empty list of number)\n  \
                    set nums of b to xs\n  append 9 to xs\n  show nums of b\n  show xs\n";
        assert_eq!(shown(text), "list of 1, 2\nlist of 1, 2, 9\n");
    }

    #[test]
    fn set_copies_at_depth() {
        let text = "feature start\n  set a to list of (list of 1, 2), (list of 3, 4)\n  set b to a\n  \
                    set item 1 of item 1 of b to 0\n  show a\n  show b\n";
        let want =
            "list of (list of 1, 2), (list of 3, 4)\nlist of (list of 0, 2), (list of 3, 4)\n";
        assert_eq!(shown(text), want);
    }

    #[test]
    fn a_deep_position_fails_with_its_list() {
        let text = "feature start\n  set grid to list of (list of 1, 2, 3)\n  \
                    set item 5 of item 1 of grid to 9\n";
        let o = run_source(text, b"");
        let want = "line 3: failure 2: there is no item 5 in item 1 of grid; it has 3 items\n";
        assert_eq!(String::from_utf8(o.stderr).unwrap(), want);
        assert_eq!(o.status, 2);
    }

    const ORDER: &str = "record Line\n  qty as number\n\nrecord Order\n  lines as list of Line\n\n";

    #[test]
    fn append_deep() {
        let text = format!(
            "{ORDER}feature start\n  set order to Order with lines (empty list of Line)\n  \
             set line to Line with qty 2\n  append line to lines of order\n  \
             append (Line with qty 5) to lines of order\n  show order\n"
        );
        let want = "Order with lines (list of (Line with qty 2), (Line with qty 5))\n";
        assert_eq!(shown(&text), want);
    }

    #[test]
    fn append_to_a_row_of_a_grid() {
        let text = "feature start\n  set grid to list of (list of 1), (list of 4)\n  \
                    append 7 to item 2 of grid\n  show grid\n";
        assert_eq!(shown(text), "list of (list of 1), (list of 4, 7)\n");
    }

    #[test]
    fn a_built_record_owns_its_list() {
        let text = format!(
            "{ORDER}feature start\n  set ls to list of (Line with qty 1)\n  \
             set r to Order with lines ls\n  append (Line with qty 9) to ls\n  show r\n  show ls\n"
        );
        let want = "Order with lines (list of (Line with qty 1))\nlist of (Line with qty 1), (Line with qty 9)\n";
        assert_eq!(shown(&text), want);
    }

    #[test]
    fn the_grid_program() {
        let text = "feature start\n  set grid to list of (list of 1, 2, 3), (list of 4, 5, 6)\n  \
                    set item 2 of item 1 of grid to 9\n  append 7 to item 2 of grid\n  \
                    for each row in grid\n    append 0 to row\n  show grid\n";
        assert_eq!(
            shown(text),
            "list of (list of 1, 9, 3, 0), (list of 4, 5, 6, 7, 0)\n"
        );
    }

    #[test]
    fn loop_variable_changes_reach_the_item() {
        let text = format!(
            "{ORDER}feature start\n  set lines to list of (Line with qty 1), (Line with qty 5)\n  \
             for each line in lines\n    add 1 to qty of line\n    multiply qty of line by 2\n  \
             show lines\n"
        );
        assert_eq!(
            shown(&text),
            "list of (Line with qty 4), (Line with qty 12)\n"
        );
    }

    #[test]
    fn a_loop_variable_holds_the_address_of_its_slot() {
        use crate::ir::Inst;
        let text = "feature start\n  set xs to list of 1, 2\n  for each x in xs\n    show x\n";
        let src = crate::source::Source::new(text);
        let program = crate::parse_source(&src).expect("parses");
        let types = crate::check::check(&program, &src).types.expect("checks");
        let m = crate::lower::lower(&program, &types, &src).expect("lowers");
        let start = m.functions.iter().find(|f| f.name == "f_start").unwrap();
        // The slot stored right after a slot address is worked out (an add) is the loop
        // variable's own: the loop head stores it, and so does each use of `x`, which derives
        // the address again (P11) and loads through it; nothing else stores to it.
        let body = &start.body;
        let own: Vec<u32> = (1..body.len())
            .filter_map(|i| match (&body[i - 1], &body[i]) {
                (Inst::Int(crate::ir::IntOp::Add), Inst::StoreSlot(slot, _)) => Some(*slot),
                _ => None,
            })
            .collect();
        assert_eq!(own.len(), 2, "the head and the use store it: {own:?}");
        assert_eq!(own[0], own[1]);
        let slot = own[0];
        let stores = body
            .iter()
            .filter(|i| matches!(i, Inst::StoreSlot(s, _) if *s == slot));
        assert_eq!(stores.count(), 2, "only the head and the use store it");
        let through = body.windows(2).any(|w| {
            matches!(w[0], Inst::StoreSlot(s, _) if s == slot)
                && matches!(w[1], Inst::Load { offset: 0, .. })
        });
        assert!(
            through,
            "reading the loop variable loads through the address"
        );
    }

    #[test]
    fn the_walked_list_cannot_change_inside_its_loop() {
        for change in [
            "append 1 to xs",
            "set xs to list of 1",
            "set item 1 of xs to 2",
        ] {
            let text = format!(
                "feature start\n  set xs to list of 1, 2\n  for each x in xs\n    {change}\n"
            );
            let all = crate::check_source(&text);
            assert_eq!(all.len(), 1, "{change}: {all:?}");
        }
    }

    #[test]
    fn an_append_works_out_its_value_before_the_address() {
        use crate::ir::Inst;
        let text = "feature nine\n  give 9\n\nfeature start\n  set grid to list of (list of 1)\n  \
                    append nine to item 1 of grid\n";
        let src = crate::source::Source::new(text);
        let program = crate::parse_source(&src).expect("parses");
        let types = crate::check::check(&program, &src).types.expect("checks");
        let m = crate::lower::lower(&program, &types, &src).expect("lowers");
        let start = m.functions.iter().find(|f| f.name == "f_start").unwrap();
        let at = |want: &dyn Fn(&Inst) -> bool| start.body.iter().position(want).unwrap();
        let call = at(&|i| matches!(i, Inst::Call(n) if n == "f_nine"));
        let whole = at(&|i| matches!(i, Inst::NumWhole));
        assert!(
            call < whole,
            "the call to nine runs before the position is checked"
        );
    }
}
