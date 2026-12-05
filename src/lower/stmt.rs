//! Lowering statements.
use super::trace::Cell;
use super::{Lowerer, Mode};
use crate::ast::print;
use crate::ast::stmt::{Stmt, StmtKind, Target};
use crate::ast::{Expr, ExprKind};
use crate::check::Ty;
use crate::diag::Diagnostic;
use crate::format;
use crate::ir::{Inst, Reg};

enum VerbOp {
    Add,
    Sub,
    Mul,
    Div,
}

impl Lowerer<'_> {
    pub fn stmts(&mut self, body: &[Stmt]) -> Result<(), Diagnostic> {
        for s in body {
            self.stmt(s)?;
        }
        Ok(())
    }

    /// Lowers `s`, then releases the owned values it read and did not store.
    fn stmt(&mut self, s: &Stmt) -> Result<(), Diagnostic> {
        let (mark, temps) = (self.pending.len(), self.scope_temps.len());
        self.stmt_kind(s)?;
        self.release_pending(mark);
        self.free_temps(temps);
        Ok(())
    }

    fn stmt_kind(&mut self, s: &Stmt) -> Result<(), Diagnostic> {
        match &s.kind {
            StmtKind::Note(_) => Ok(()),
            StmtKind::Show(items) => {
                self.mark_line(s.line);
                if self.mode == Mode::Trace {
                    return self.show_event(s.line, items);
                }
                for item in items {
                    self.show_item(item)?;
                }
                self.push_text(b"\n");
                self.call("out_text");
                Ok(())
            }
            StmtKind::Set {
                target: Target::Var(name),
                value,
            } if self.is_number(value)
                || self.is_truth(value)
                || self.may_be_nothing(value)
                || self.is_text(value)
                || self.record_type(value).is_some()
                || self.list_item_type(value).is_some() =>
            {
                self.mark_line(s.line);
                self.own(value)?;
                if self.mode == Mode::Trace {
                    self.set_event(s.line, name, false);
                }
                // P7: the new value is stored first, then the old one is released.
                self.replace_slot(self.slots[name], &Target::Var(name.clone()));
                Ok(())
            }
            StmtKind::Append { value, target } => {
                self.mark_line(s.line);
                self.append(value, target)
            }
            StmtKind::Set { target, value } if !matches!(target, Target::Var(_)) => {
                self.mark_line(s.line);
                self.set_path(target, value)
            }
            StmtKind::Ask { question, into } => {
                self.mark_line(s.line);
                self.read(question)?;
                if self.mode == Mode::Trace {
                    return self.ask_event(s.line, into);
                }
                self.emit(Inst::Push(Reg::A));
                self.emit(Inst::Const(Reg::A, self.pack(s.line)));
                self.emit(Inst::Push(Reg::A));
                self.call("ask");
                self.replace_slot(self.slots[into], &Target::Var(into.clone()));
                Ok(())
            }
            StmtKind::Add { value, target } => self.verb(s, target, value, VerbOp::Add),
            StmtKind::Subtract { value, target } => self.verb(s, target, value, VerbOp::Sub),
            StmtKind::Multiply { by, target } => self.verb(s, target, by, VerbOp::Mul),
            StmtKind::Divide { by, target } => self.verb(s, target, by, VerbOp::Div),
            StmtKind::If {
                branches,
                otherwise,
            } => self.if_chain(branches, otherwise.as_deref()),
            StmtKind::RepeatWhile { cond, body } => self.repeat_while(cond, body),
            StmtKind::ForEachRange {
                var,
                from,
                to,
                body,
            } => self.count(s.line, var, from, to, body),
            StmtKind::ForEachIn { var, list, body } => {
                self.mark_line(s.line);
                self.for_each(s.line, var, list, body)
            }
            StmtKind::Give(value) => {
                self.mark_line(s.line);
                let mark = self.pending.len();
                self.own(value)?;
                // The value is owned first, so what it read can go before the return.
                self.release_pending(mark);
                if self.holds_blocks() {
                    // The result survives the teardown, even a local being torn down: `own`
                    // took a reference to it.
                    let result = self.new_temp();
                    self.emit(Inst::StoreSlot(result, Reg::A));
                    self.teardown();
                    self.emit(Inst::LoadSlot(Reg::A, result));
                }
                self.emit(Inst::Return);
                Ok(())
            }
            StmtKind::Run {
                feature,
                file,
                inputs,
            } => {
                self.mark_line(s.line);
                self.feature_call(feature, file.as_deref(), inputs)
            }
            StmtKind::Skip | StmtKind::Stop => {
                let (skip, stop) = *self.loops.last().expect("skip and stop sit inside a loop");
                let target = if matches!(s.kind, StmtKind::Skip) {
                    skip
                } else {
                    stop
                };
                self.emit(Inst::Jump(target));
                Ok(())
            }
            StmtKind::Expect(cond) if self.mode == Mode::Test => {
                self.line = s.line;
                let fail = self.expect_failed(&print::expr(cond));
                self.condition(cond, fail)
            }
            StmtKind::Input(items) if self.mode == Mode::Test => {
                self.mark_line(s.line);
                for item in items {
                    // The answers list keeps what it is given, so it holds a reference.
                    self.own(item)?;
                    self.emit(Inst::Push(Reg::A));
                    self.emit(Inst::Const(Reg::A, self.pack(s.line)));
                    self.emit(Inst::Push(Reg::A));
                    self.call("test_input");
                }
                Ok(())
            }
            StmtKind::Clear(name, file) => {
                self.mark_line(s.line);
                let index = self.cx.table_slot_of(name, file.as_deref());
                let index = index.expect("the checker found the table");
                self.clear_table(index);
                self.file_event(index, "clear");
                Ok(())
            }
            StmtKind::Load(name, file) => {
                self.mark_line(s.line);
                let index = self.cx.table_slot_of(name, file.as_deref());
                let index = index.expect("the checker found the table");
                self.read_table(index)?;
                self.file_event(index, "load");
                Ok(())
            }
            StmtKind::Save(name, file) => {
                self.mark_line(s.line);
                let index = self.cx.table_slot_of(name, file.as_deref());
                let index = index.expect("the checker found the table");
                self.save_table(index, file.as_deref())?;
                self.file_event(index, "save");
                Ok(())
            }
            _ => Err(self.cannot_build(s)),
        }
    }

    /// `place = place <op> operand`: the operand goes to `b`, the current value to `a`.
    fn verb(
        &mut self,
        s: &Stmt,
        target: &Target,
        operand: &Expr,
        op: VerbOp,
    ) -> Result<(), Diagnostic> {
        // The operand is worked out before the path is followed (D44).
        self.mark_line(s.line);
        self.expr(operand)?;
        // A variable needs no address; any other path leaves its slot's address in `at`.
        let mut cell = None;
        // A target declared `number or nothing` holds a box: read through it, and store a new
        // box, so a box another value shares is never changed (R15).
        let boxed = self.declared_ty(target) == Ty::Maybe(Box::new(Ty::Number));
        if let Target::Var(name) = target {
            self.emit(Inst::Move {
                to: Reg::B,
                from: Reg::A,
            });
            self.emit(Inst::LoadSlot(Reg::A, self.slots[name]));
        } else {
            let (held, at) = (self.new_temp(), self.new_temp());
            self.emit(Inst::StoreSlot(held, Reg::A));
            self.path_items.clear();
            let (_, index) = self.place(target)?;
            let steps = std::mem::take(&mut self.path_items);
            self.emit(Inst::StoreSlot(at, Reg::A));
            self.emit(Inst::Load {
                to: Reg::A,
                base: Reg::A,
                offset: 0,
            });
            self.emit(Inst::LoadSlot(Reg::B, held));
            cell = Some((at, index, steps));
        }
        if boxed {
            self.unbox_a();
        }
        // One line: a wrapped statement's continuation lines lose their indentation.
        let lines = format::print::stmt(s, 0);
        let text = lines.iter().map(|l| l.trim()).collect::<Vec<_>>().join(" ");
        let range = self.out_of_range(&text);
        let inst = match op {
            VerbOp::Add => Inst::NumAdd { range },
            VerbOp::Sub => Inst::NumSub { range },
            VerbOp::Mul => Inst::NumMul { range },
            VerbOp::Div => Inst::NumDiv {
                zero: self.divide_by_zero(&print::expr(operand)),
                range,
            },
        };
        self.emit(inst);
        // The new box goes in first, so the event reads old and new alike through the declared
        // type, as the slot holds them.
        if boxed {
            self.box_a();
        }
        if self.mode == Mode::Trace {
            let ty = self.declared_ty(target);
            match (target, &cell) {
                (Target::Var(name), _) => self.set_event(s.line, name, true),
                (_, Some((at, index, steps))) => {
                    let of = Cell::of(target, (*index, steps.clone()), *at);
                    self.cell_set_event(&of, &ty);
                }
                _ => {}
            }
        }
        let Some((at, ..)) = cell else {
            // The old box is released after the new one is stored (P7, R15).
            self.replace_slot(self.slots[target.root()], target);
            return Ok(());
        };
        let old = if boxed { self.new_temp() } else { 0 };
        if boxed {
            self.emit(Inst::Move {
                to: Reg::B,
                from: Reg::A,
            });
            self.emit(Inst::LoadSlot(Reg::A, at));
            self.emit(Inst::Load {
                to: Reg::A,
                base: Reg::A,
                offset: 0,
            });
            self.emit(Inst::StoreSlot(old, Reg::A));
            self.emit(Inst::Move {
                to: Reg::A,
                from: Reg::B,
            });
        }
        self.emit(Inst::Move {
            to: Reg::B,
            from: Reg::A,
        });
        self.emit(Inst::LoadSlot(Reg::A, at));
        self.emit(Inst::Store {
            base: Reg::A,
            offset: 0,
            from: Reg::B,
        });
        if boxed {
            self.emit(Inst::LoadSlot(Reg::A, old));
            self.release_old(target);
        }
        Ok(())
    }

    fn cannot_build(&self, s: &Stmt) -> Diagnostic {
        Diagnostic::error(
            self.cx.src(),
            s.line,
            "this compiler cannot build this statement yet",
        )
    }

    pub fn is_number(&self, e: &Expr) -> bool {
        matches!(
            self.types.expr_types.get(e.id.0 as usize),
            Some(Some(Ty::Number))
        )
    }

    /// Whether `e` is `nothing` or a value that may be.
    pub fn may_be_nothing(&self, e: &Expr) -> bool {
        matches!(
            self.types.expr_types.get(e.id.0 as usize),
            Some(Some(Ty::Maybe(_) | Ty::NothingLit))
        )
    }

    pub fn is_text(&self, e: &Expr) -> bool {
        matches!(
            self.types.expr_types.get(e.id.0 as usize),
            Some(Some(Ty::Text))
        )
    }

    fn show_item(&mut self, item: &Expr) -> Result<(), Diagnostic> {
        if let ExprKind::Text(text) = &item.kind {
            self.push_text(text.as_bytes());
            self.call("out_text");
            return Ok(());
        }
        self.read(item)?;
        self.show_loaded(item)
    }

    /// Shows `item`, whose value is in `a`, by its type.
    fn show_loaded(&mut self, item: &Expr) -> Result<(), Diagnostic> {
        match () {
            _ if self.is_text(item) => {
                self.emit(Inst::Push(Reg::A));
                self.call("out_text");
            }
            _ if self.is_number(item) => {
                self.emit(Inst::Push(Reg::A));
                self.call("out_number");
            }
            _ if self.is_truth(item) => self.show_truth(),
            _ if self.record_type(item).is_some() => {
                self.show_record(self.record_type(item).expect("just checked"));
            }
            _ if self.list_item_type(item).is_some() => {
                self.show_list(&self.list_item_type(item).expect("just checked"));
            }
            _ if self.maybe_type(item).is_some() => {
                self.show_typed(&self.maybe_type(item).expect("just checked"));
            }
            _ => {
                return Err(Diagnostic::error(
                    self.cx.src(),
                    item.line,
                    "this compiler cannot build this expression yet",
                ));
            }
        }
        Ok(())
    }

    /// A trace build's `show`: every item is evaluated into a hidden slot first, so no user
    /// code (a call that writes its own events) runs while the event is open; then the event
    /// is opened and each item written from its slot. A failure part-way through the items
    /// therefore comes before the event, which is then not written.
    fn show_event(&mut self, line: u32, items: &[Expr]) -> Result<(), Diagnostic> {
        let mut slots = Vec::new();
        for (at, item) in items.iter().enumerate() {
            let slot = if matches!(item.kind, ExprKind::Text(_)) {
                None
            } else {
                let later: Vec<&Expr> = items[at + 1..].iter().collect();
                self.expr(item)?;
                let slot = self.new_temp();
                self.emit(Inst::StoreSlot(slot, Reg::A));
                // Released after the event closes (S§8 item 15), at the end of the statement.
                // A value borrowed from a table is kept while a later item can run code (R33).
                self.hold_before(item, &later);
                Some(slot)
            };
            slots.push(slot);
        }
        self.ev_open(line, "show");
        self.ev_key("text");
        self.ev_raw("\"");
        self.set_open(true);
        self.set_escaping(true);
        for (item, slot) in items.iter().zip(slots) {
            match slot {
                Some(slot) => {
                    self.emit(Inst::LoadSlot(Reg::A, slot));
                    self.show_loaded(item)?;
                }
                None => self.show_item(item)?,
            }
        }
        self.set_escaping(false);
        self.set_open(false);
        self.ev_raw("\"");
        self.ev_close();
        Ok(())
    }

    /// A traced `ask`, with the question text in `a`: it goes into a hidden slot first (no user
    /// code runs while an event is open), `ask` shows it as a `show` event and reads the
    /// answer, which is stored in the variable, then the `ask` event records both.
    fn ask_event(&mut self, line: u32, into: &str) -> Result<(), Diagnostic> {
        let question = self.new_temp();
        self.emit(Inst::StoreSlot(question, Reg::A));
        self.emit(Inst::Push(Reg::A));
        self.emit(Inst::Const(Reg::A, self.pack(line)));
        self.emit(Inst::Push(Reg::A));
        self.call("ask");
        let answer = self.slots[into];
        self.replace_slot(answer, &Target::Var(into.to_string()));
        self.set_made(into);
        self.ev_open(line, "ask");
        self.ev_key("name");
        self.ev_fixed_text(into);
        self.ev_key("question");
        self.ev_text_from_slot(question);
        self.ev_key("answer");
        self.ev_text_from_slot(answer);
        self.ev_close();
        Ok(())
    }
}
