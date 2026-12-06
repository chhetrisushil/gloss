//! Lowering lists. A list is the address of a header `[count, capacity, items]`; `items` is
//! the address of `capacity` 8-byte slots (see `ir::Desc`).
use super::copy::path_of;
use super::{Lowerer, Mode, Walk};
use crate::ast::print;
use crate::ast::stmt::{Stmt, Target};
use crate::ast::{Expr, ExprKind, Fact};
use crate::check::Ty;
use crate::check::rules::target_text;
use crate::diag::Diagnostic;
use crate::ir::{Cond, Data, Desc, Inst, IntOp, Reg, Shift};
use crate::number::SCALE;

/// The offset of the count, the capacity and the items address in a header.
const COUNT: i32 = 0;
const ITEMS: i32 = 16;

/// A new list has room for at least this many items.
const MIN_ROOM: usize = 4;

impl Lowerer<'_> {
    /// The type of `e`, which the checker found.
    pub fn expr_ty(&self, e: &Expr) -> Ty {
        match self.types.expr_types.get(e.id.0 as usize) {
            Some(Some(ty)) => ty.clone(),
            _ => unreachable!("the checker types every value it lets through"),
        }
    }

    /// The item type of `e`, when it is a list.
    pub fn list_item_type(&self, e: &Expr) -> Option<Ty> {
        match self.types.expr_types.get(e.id.0 as usize) {
            Some(Some(Ty::List(item))) => Some((**item).clone()),
            Some(Some(Ty::Table { record, .. })) => Some(Ty::Record(record.clone())),
            _ => None,
        }
    }

    /// The descriptor of values of type `ty`: scalars, records and lists of them.
    pub fn type_desc(&mut self, ty: &Ty) -> u32 {
        match ty {
            Ty::Record(name) => self.record_desc(name),
            Ty::List(item) => {
                let item = self.type_desc(item);
                self.module.desc(Desc::List(item))
            }
            Ty::Table { record, .. } => {
                self.type_desc(&Ty::List(Box::new(Ty::Record(record.clone()))))
            }
            Ty::Maybe(inner) => {
                let inner = self.type_desc(inner);
                self.module.desc(Desc::Maybe(inner))
            }
            Ty::Text => self.module.desc(Desc::Text),
            Ty::Truth => self.module.desc(Desc::Truth),
            _ => self.module.desc(Desc::Number),
        }
    }

    /// Shows the list in `a`, whose items have type `item`.
    pub fn show_list(&mut self, item: &Ty) {
        self.show_typed(&Ty::List(Box::new(item.clone())));
    }

    /// Shows the value in `a`, which has type `ty`, by its descriptor.
    pub fn show_typed(&mut self, ty: &Ty) {
        let desc = self.type_desc(ty);
        self.emit(Inst::Push(Reg::A));
        self.emit(Inst::AddressOf(Reg::A, Data::Desc(desc)));
        self.emit(Inst::Push(Reg::A));
        self.emit(Inst::Const(Reg::A, self.line_const()));
        self.emit(Inst::Push(Reg::A));
        self.call("show_value");
    }

    /// `list of a, b, …` and `empty list of T`: the header, then each item in the order written.
    pub fn build_list(&mut self, items: &[Expr]) -> Result<(), Diagnostic> {
        let head = self.new_temp();
        self.emit(Inst::Const(Reg::A, items.len().max(MIN_ROOM) as i64));
        self.emit(Inst::Push(Reg::A));
        self.emit(Inst::Const(Reg::A, self.line_const()));
        self.emit(Inst::Push(Reg::A));
        self.call("list_new");
        self.emit(Inst::StoreSlot(head, Reg::A));
        for (i, item) in items.iter().enumerate() {
            self.own(item)?;
            self.emit(Inst::Move {
                to: Reg::B,
                from: Reg::A,
            });
            self.emit(Inst::LoadSlot(Reg::A, head));
            self.emit(Inst::Load {
                to: Reg::A,
                base: Reg::A,
                offset: ITEMS,
            });
            self.emit(Inst::Store {
                base: Reg::A,
                offset: 8 * i as i32,
                from: Reg::B,
            });
        }
        self.emit(Inst::Const(Reg::B, items.len() as i64));
        self.emit(Inst::LoadSlot(Reg::A, head));
        self.emit(Inst::Store {
            base: Reg::A,
            offset: COUNT,
            from: Reg::B,
        });
        Ok(())
    }

    /// `count of xs`, as a number.
    pub fn list_count(&mut self, of: &Expr) -> Result<(), Diagnostic> {
        self.read(of)?;
        self.emit(Inst::Load {
            to: Reg::A,
            base: Reg::A,
            offset: COUNT,
        });
        self.emit(Inst::Const(Reg::B, SCALE));
        self.emit(Inst::Int(IntOp::Mul));
        Ok(())
    }

    /// `first of xs` or `last of xs`; an empty list is failure 2.
    pub fn list_end(&mut self, fact: Fact, of: &Expr) -> Result<(), Diagnostic> {
        let list = self.new_temp();
        self.read(of)?;
        self.emit(Inst::StoreSlot(list, Reg::A));
        self.emit(Inst::Load {
            to: Reg::A,
            base: Reg::A,
            offset: COUNT,
        });
        self.emit(Inst::Const(Reg::B, 0));
        self.emit(Inst::Compare);
        let which = if fact == Fact::First { "first" } else { "last" };
        let empty = self.no_end_item(which, &print::expr(of));
        self.emit(Inst::JumpIf(Cond::Eq, empty));
        if fact == Fact::First {
            self.emit(Inst::Const(Reg::A, 0));
        } else {
            self.emit(Inst::AddImm(Reg::A, -1));
        }
        self.slot_address(list);
        self.load_a();
        Ok(())
    }

    /// `item p of xs`.
    pub fn item_of(&mut self, position: &Expr, of: &Expr) -> Result<(), Diagnostic> {
        // A chain of names, fields and items has no call but its positions: they are all worked
        // out, root first, before any list is loaded.
        let mut chain = Vec::new();
        if self.chain_positions(of, &mut chain) {
            chain.push(position);
            self.work_out(chain)?;
        }
        let list = self.new_temp();
        self.read(of)?;
        self.emit(Inst::StoreSlot(list, Reg::A));
        self.item_address(list, &print::expr(of), position)?;
        self.load_a();
        Ok(())
    }

    /// Adds the positions of the items on the path `e` names, root first, to `out`. Gives
    /// whether `e` is only names, fields and items, so nothing else runs while it is followed.
    fn chain_positions<'e>(&self, e: &'e Expr, out: &mut Vec<&'e Expr>) -> bool {
        match &e.kind {
            ExprKind::Paren(inner) | ExprKind::FieldOf { of: inner, .. } => {
                self.chain_positions(inner, out)
            }
            ExprKind::Name(_) => !matches!(
                self.types.names.get(&e.id),
                Some(crate::check::NameKind::FeatureCall)
            ),
            ExprKind::ItemOf { position, of } => {
                let pure = self.chain_positions(of, out);
                out.push(position);
                pure
            }
            _ => false,
        }
    }

    /// Whether working out `e` can run a feature: it holds a call, or the name of a feature
    /// that needs no input. Anything else only reads names and literals.
    pub fn runs_code(&self, e: &Expr) -> bool {
        match &e.kind {
            ExprKind::Call { .. } | ExprKind::InFile { .. } => true,
            ExprKind::Name(_) => matches!(
                self.types.names.get(&e.id),
                Some(crate::check::NameKind::FeatureCall)
            ),
            ExprKind::Paren(x)
            | ExprKind::FieldOf { of: x, .. }
            | ExprKind::Fact { of: x, .. }
            | ExprKind::Negate(x)
            | ExprKind::Convert { value: x, .. }
            | ExprKind::IsNumber { value: x, .. }
            | ExprKind::Not(x) => self.runs_code(x),
            ExprKind::ItemOf { position: a, of: b }
            | ExprKind::Remainder { of: a, by: b }
            | ExprKind::Binary {
                left: a, right: b, ..
            }
            | ExprKind::Compare {
                left: a, right: b, ..
            } => self.runs_code(a) || self.runs_code(b),
            ExprKind::BuildList(xs) | ExprKind::And(xs) | ExprKind::Or(xs) => {
                xs.iter().any(|x| self.runs_code(x))
            }
            ExprKind::BuildRecord { fields, .. } => fields.iter().any(|(_, x)| self.runs_code(x)),
            ExprKind::Number(_)
            | ExprKind::Text(_)
            | ExprKind::Truth(_)
            | ExprKind::Shown
            | ExprKind::EmptyList(_)
            | ExprKind::Nothing(_) => false,
        }
    }

    /// Works out the positions that must be worked out early, in order, each into a hidden slot
    /// that `item_address` takes, so a call in one runs before any list on the path is loaded
    /// (R31). Those are the positions up to the last one that can run code; a later one is read
    /// in place, since nothing can change what it reads before then.
    pub fn work_out(&mut self, positions: Vec<&Expr>) -> Result<(), Diagnostic> {
        let early = positions.iter().rposition(|p| self.runs_code(p));
        let early = early.map_or(0, |last| last + 1);
        for position in positions.into_iter().take(early) {
            if self.positions.contains_key(&position.id.0)
                || self.fixed.contains_key(&position.id.0)
            {
                continue;
            }
            self.expr(position)?;
            let slot = self.new_temp();
            self.emit(Inst::StoreSlot(slot, Reg::A));
            self.positions.insert(position.id.0, slot);
        }
        Ok(())
    }

    /// The address of item `position` of the list in slot `list`, whose source is `source`,
    /// in `a`; the slot returned holds the whole position. The position must be whole
    /// (failure 3) and in 1 to the count (failure 2).
    pub fn item_address(
        &mut self,
        list: u32,
        source: &str,
        position: &Expr,
    ) -> Result<u32, Diagnostic> {
        let (pos, index) = (self.new_temp(), self.new_temp());
        match self.positions.remove(&position.id.0) {
            Some(done) => self.emit(Inst::LoadSlot(Reg::A, done)),
            None => self.expr(position)?,
        }
        self.emit(Inst::StoreSlot(pos, Reg::A));
        self.emit(Inst::Move {
            to: Reg::B,
            from: Reg::A,
        });
        self.emit(Inst::NumWhole);
        self.emit(Inst::Compare);
        let fractional = self.bad_position(&print::expr(position), pos);
        self.emit(Inst::JumpIf(Cond::Ne, fractional));
        let missing = self.no_item(source, pos, list);
        self.emit(Inst::LoadSlot(Reg::A, pos));
        self.emit(Inst::Const(Reg::B, SCALE));
        self.emit(Inst::Int(IntOp::Div));
        self.emit(Inst::StoreSlot(index, Reg::A));
        self.emit(Inst::Const(Reg::B, 1));
        self.emit(Inst::Compare);
        self.emit(Inst::JumpIf(Cond::Lt, missing));
        self.emit(Inst::LoadSlot(Reg::B, list));
        self.emit(Inst::Load {
            to: Reg::B,
            base: Reg::B,
            offset: COUNT,
        });
        self.emit(Inst::Compare);
        self.emit(Inst::JumpIf(Cond::Gt, missing));
        self.emit(Inst::LoadSlot(Reg::A, index));
        self.emit(Inst::AddImm(Reg::A, -1));
        self.slot_address(list);
        Ok(index)
    }

    /// With the zero-based index in `a`: the address of that slot of the list in `list`.
    fn slot_address(&mut self, list: u32) {
        self.emit(Inst::Shift(Shift::Left, 3));
        self.emit(Inst::LoadSlot(Reg::B, list));
        self.emit(Inst::Load {
            to: Reg::B,
            base: Reg::B,
            offset: ITEMS,
        });
        self.emit(Inst::Int(IntOp::Add));
    }

    /// Replaces the address in `a` by the slot's value.
    fn load_a(&mut self) {
        self.emit(Inst::Load {
            to: Reg::A,
            base: Reg::A,
            offset: 0,
        });
    }

    /// `append v to target`: the runtime puts it at the end and grows the list when it is full.
    /// The path is followed to the list's header, which never moves, so the item lands in the
    /// list the path names.
    pub fn append(&mut self, value: &Expr, target: &Target) -> Result<(), Diagnostic> {
        let item = self.new_temp();
        self.own(value)?;
        self.emit(Inst::StoreSlot(item, Reg::A));
        // The list is made unique first (P10), whatever names it: a variable, a table, a loop
        // variable or a path.
        self.path_items.clear();
        self.load_target(target)?;
        let steps = std::mem::take(&mut self.path_items);
        let slot = self.new_temp();
        self.emit(Inst::StoreSlot(slot, Reg::A));
        self.emit(Inst::LoadSlot(Reg::A, slot));
        self.emit(Inst::Push(Reg::A));
        self.emit(Inst::LoadSlot(Reg::A, item));
        self.emit(Inst::Push(Reg::A));
        self.emit(Inst::Const(Reg::A, self.line_const()));
        self.emit(Inst::Push(Reg::A));
        self.call("list_push");
        if self.mode == Mode::Trace {
            // A bare name (a loop variable too, R41) is the list itself; only a longer path is named.
            let path = (!matches!(target, Target::Var(_))).then(|| target_text(target));
            let root = self.root_shown(target);
            let at = (root.as_str(), path.as_deref());
            self.append_event(at, &steps, (slot, item), &self.expr_ty(value));
        }
        Ok(())
    }

    /// The slot of item `at` of the list in `a`, which is the walk's current item: stored in the
    /// loop variable `var`'s slot (D71) and left in `a`. The checker keeps the list from
    /// changing, but a position past the list's count fails as item failure 2 does, so no read
    /// goes past the list.
    pub fn walk_slot(&mut self, var: &str, walk: &Walk) {
        let list = self.new_temp();
        self.emit(Inst::StoreSlot(list, Reg::A));
        let pos = self.new_temp();
        self.emit(Inst::LoadSlot(Reg::A, walk.at));
        self.emit(Inst::AddImm(Reg::A, 1));
        self.emit(Inst::Const(Reg::B, SCALE));
        self.emit(Inst::Int(IntOp::Mul));
        self.emit(Inst::StoreSlot(pos, Reg::A));
        let missing = self.no_item(&print::expr(&walk.list), pos, list);
        self.emit(Inst::LoadSlot(Reg::A, walk.at));
        self.emit(Inst::LoadSlot(Reg::B, list));
        self.emit(Inst::Load {
            to: Reg::B,
            base: Reg::B,
            offset: COUNT,
        });
        self.emit(Inst::Compare);
        self.emit(Inst::JumpIf(Cond::Ge, missing));
        self.emit(Inst::LoadSlot(Reg::A, walk.at));
        self.slot_address(list);
        self.emit(Inst::StoreSlot(self.slots[var], Reg::A));
    }

    /// Derives the loop variable `var`'s item slot again, from the walked list as it is now.
    pub fn item_address_of_walk(&mut self, var: &str, walk: &Walk) -> Result<(), Diagnostic> {
        self.expr(&walk.list)?;
        self.walk_slot(var, walk);
        Ok(())
    }

    /// Works out what a walk of `list` holds across statements, once, before the walk: a root
    /// that no name holds (a call result, `shown`, a field of one) goes into an owned hidden temp,
    /// released at the loop's exit, at `stop` and in teardown (P11), and every index of the path
    /// that is not a literal goes into a hidden slot. Lowering the path afterwards loads those
    /// slots, so a change in the body cannot move what the walk reads. Gives the path as a target.
    fn fix_walk(&mut self, list: &Expr) -> Result<Target, Diagnostic> {
        let (root, named) = self.walk_root(list);
        let stand_in = if named {
            None
        } else {
            Some(self.hold_walk_root(root)?)
        };
        let mut steps = Vec::new();
        let mut at = list;
        while let ExprKind::Paren(of) | ExprKind::FieldOf { of, .. } | ExprKind::ItemOf { of, .. } =
            &at.kind
        {
            steps.push(at);
            at = &**of;
        }
        for step in steps.iter().rev() {
            let ExprKind::ItemOf { position, .. } = &step.kind else {
                continue;
            };
            if !matches!(position.kind, ExprKind::Number(_)) {
                self.expr(position)?;
                let slot = self.new_temp();
                self.emit(Inst::StoreSlot(slot, Reg::A));
                self.fixed.insert(position.id.0, slot);
            }
        }
        let stand_in = stand_in.as_ref().map(|(id, name)| (*id, name.as_str()));
        Ok(path_of(list, stand_in).expect("a walked path is names, fields and items"))
    }

    /// `for each x in xs`: the position lives in a hidden slot, and each turn re-derives the
    /// list from its root and the item's slot address from the position (D71, P11), so the
    /// walk holds no list or item address across statements: a `unique` in the body, or a
    /// callee's, may replace any block on the path, and the next turn and the next use of `x`
    /// see the list as it is then. The bound is the length of the list as re-derived. A change
    /// through `x` (`append 0 to row`, `add 1 to qty of line`) is an ordinary change of the
    /// path, which makes each step unique. The checker refuses to append to, set, clear or load
    /// the list, or replace one of its items, while the loop walks it (M2-R34), so the length
    /// never changes and the position stays in range.
    pub fn for_each(
        &mut self,
        line: u32,
        var: &str,
        list: &Expr,
        body: &[Stmt],
    ) -> Result<(), Diagnostic> {
        let at = self.new_temp();
        let mark = self.pending.len();
        let path = self.fix_walk(list)?;
        let steps = self.walk_positions(list)?;
        self.emit(Inst::Const(Reg::A, 0));
        self.emit(Inst::StoreSlot(at, Reg::A));
        let (top, next, exit) = (self.new_label(), self.new_label(), self.new_label());
        self.emit(Inst::Mark(top));
        self.expr(list)?;
        let held = self.new_temp();
        self.emit(Inst::StoreSlot(held, Reg::A));
        self.emit(Inst::LoadSlot(Reg::A, at));
        self.emit(Inst::LoadSlot(Reg::B, held));
        self.emit(Inst::Load {
            to: Reg::B,
            base: Reg::B,
            offset: COUNT,
        });
        self.emit(Inst::Compare);
        self.emit(Inst::JumpIf(Cond::Ge, exit));
        self.slot_address(held);
        self.emit(Inst::StoreSlot(self.slots[var], Reg::A));
        let item = self
            .list_item_type(list)
            .expect("the checker knows the list");
        if let Some(turn) = self.begin_turns() {
            self.emit(Inst::LoadSlot(Reg::A, at));
            self.emit(Inst::AddImm(Reg::A, 1));
            self.emit(Inst::StoreSlot(turn, Reg::A));
            // The event writes the item's value, so it is loaded through the address first.
            let value = self.new_temp();
            self.emit(Inst::LoadSlot(Reg::A, self.slots[var]));
            self.load_a();
            self.emit(Inst::StoreSlot(value, Reg::A));
            self.loop_event(line, var, &item, (turn, value), &steps);
        }
        let walk = Walk {
            list: list.clone(),
            path,
            at,
        };
        let before = self.walks.insert(var.to_string(), walk);
        let done = self.loop_body(var, item, (next, exit), body);
        match before {
            Some(walk) => self.walks.insert(var.to_string(), walk),
            None => self.walks.remove(var),
        };
        done?;
        self.emit(Inst::Line(line));
        self.emit(Inst::Mark(next));
        self.emit(Inst::LoadSlot(Reg::A, at));
        self.emit(Inst::AddImm(Reg::A, 1));
        self.emit(Inst::StoreSlot(at, Reg::A));
        self.emit(Inst::Jump(top));
        self.emit(Inst::Mark(exit));
        self.release_pending(mark);
        Ok(())
    }
}
