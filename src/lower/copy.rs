//! Ownership: every expression of a heap type is owned (it gives the receiver a reference) or
//! borrowed (it names a value someone else holds). A store takes an owned value, so a borrowed
//! one is retained, and two names may share a block until a change copies it (`unique`).
use super::Lowerer;
use crate::ast::stmt::Target;
use crate::ast::{Conversion, Expr, ExprKind, Fact};
use crate::check::{NameKind, Ty};
use crate::diag::Diagnostic;
use crate::ir::{Data, Inst, Reg};

/// What an expression's value is to the code that receives it (P6).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ownership {
    /// The receiver gets a reference of its own.
    Owned,
    /// The value is held elsewhere; a store must take a reference.
    Borrowed,
    /// A number or truth that is not boxed: there is nothing to count.
    Scalar,
}

impl Lowerer<'_> {
    /// Whether the value of `e` is owned, borrowed or a plain scalar. A number or truth is a
    /// scalar unless the checker marks it boxed, and `box_value` makes an owned box. The match
    /// over `ExprKind` has no wildcard arm, so a new kind of expression must be classified
    /// here; the `NameKind` match names every kind too.
    pub fn ownership(&self, e: &Expr) -> Ownership {
        let ty = self.types.expr_types.get(e.id.0 as usize);
        if matches!(ty, Some(Some(Ty::Number | Ty::Truth))) {
            return if self.types.boxed.contains(&e.id) {
                Ownership::Owned
            } else {
                Ownership::Scalar
            };
        }
        // The root of a walked list is held by the walk, whatever made it.
        if self.fixed.contains_key(&e.id.0) {
            return Ownership::Borrowed;
        }
        match &e.kind {
            ExprKind::BuildRecord { .. }
            | ExprKind::BuildList(_)
            | ExprKind::EmptyList(_)
            | ExprKind::Call { .. }
            | ExprKind::Shown
            | ExprKind::Convert {
                to: Conversion::ToText | Conversion::ToTextPlaces(_),
                ..
            } => Ownership::Owned,
            // A zero-input feature of another file runs; a table of another file is held.
            ExprKind::InFile { name, file } => {
                let there = &self.cx.units[self.cx.unit_in(Some(file))].program;
                if there.features().any(|f| f.name == *name) {
                    Ownership::Owned
                } else {
                    Ownership::Borrowed
                }
            }
            // A zero-input feature call is also a `Name`.
            ExprKind::Name(_) => match self.types.names.get(&e.id) {
                Some(NameKind::FeatureCall) => Ownership::Owned,
                Some(NameKind::Variable | NameKind::LoopVariable | NameKind::Input)
                | Some(NameKind::Table)
                | None => Ownership::Borrowed,
            },
            ExprKind::Text(_)
            | ExprKind::Nothing(_)
            | ExprKind::FieldOf { .. }
            | ExprKind::ItemOf { .. }
            | ExprKind::Fact {
                fact: Fact::First | Fact::Last,
                ..
            } => Ownership::Borrowed,
            ExprKind::Paren(inner) => self.ownership(inner),
            ExprKind::Number(_)
            | ExprKind::Truth(_)
            | ExprKind::Fact {
                fact: Fact::Count | Fact::Whole,
                ..
            }
            | ExprKind::Remainder { .. }
            | ExprKind::Negate(_)
            | ExprKind::Convert {
                to: Conversion::ToNumber,
                ..
            }
            | ExprKind::Binary { .. }
            | ExprKind::Compare { .. }
            | ExprKind::IsNumber { .. }
            | ExprKind::Not(_)
            | ExprKind::And(_)
            | ExprKind::Or(_) => Ownership::Scalar,
        }
    }

    /// Whether `e` is `nothing` (0), which has nothing to count or copy.
    fn is_nothing(e: &Expr) -> bool {
        match &e.kind {
            ExprKind::Nothing(_) => true,
            ExprKind::Paren(inner) => Self::is_nothing(inner),
            _ => false,
        }
    }

    /// The value of `e` in `a`, owned: a borrowed value is retained. A store takes its value
    /// from here.
    pub fn own(&mut self, e: &Expr) -> Result<(), Diagnostic> {
        self.expr(e)?;
        if self.ownership(e) == Ownership::Borrowed && !Self::is_nothing(e) {
            self.take_reference(e);
        }
        Ok(())
    }

    /// Makes the borrowed value of `e` in `a` one the receiver owns.
    fn take_reference(&mut self, e: &Expr) {
        match self.types.expr_types.get(e.id.0 as usize) {
            // A text literal is immortal, so a store need not count it.
            Some(Some(Ty::Text)) if matches!(e.kind, ExprKind::Text(_)) => {}
            // A record or list is shared, not copied: a change copies what it touches (P10).
            Some(Some(
                Ty::Text | Ty::Record(_) | Ty::List(_) | Ty::Table { .. } | Ty::Maybe(_),
            )) => {
                self.emit(Inst::Push(Reg::A));
                self.emit(Inst::Push(Reg::A));
                self.call("retain");
                self.emit(Inst::Pop(Reg::A));
            }
            _ => {}
        }
    }

    /// Lowers `e` for a reader that only looks at it: an owned value is kept in a hidden slot
    /// until `release_pending`, which runs once the reader is done with what it read (P6, P8).
    pub fn read(&mut self, e: &Expr) -> Result<(), Diagnostic> {
        self.expr(e)?;
        self.hold(e);
        Ok(())
    }

    /// `read` for an operand that waits while `later` is worked out. A value borrowed from a
    /// table is retained when `later` can run code, which may replace the table (R33).
    pub fn read_before(&mut self, e: &Expr, later: &[&Expr]) -> Result<(), Diagnostic> {
        self.expr(e)?;
        self.hold_before(e, later);
        Ok(())
    }

    /// `hold` for the value of `e`, in `a`, that is used after `later` is worked out.
    pub fn hold_before(&mut self, e: &Expr, later: &[&Expr]) {
        if self.table_rooted(e) && later.iter().any(|x| self.runs_code(x)) {
            self.hold_reference(e);
        } else {
            self.hold(e);
        }
    }

    /// Keeps the value of `e`, in `a`, to release later when it is owned and a block.
    pub fn hold(&mut self, e: &Expr) {
        if self.ownership(e) != Ownership::Owned {
            return;
        }
        let ty = match self.types.expr_types.get(e.id.0 as usize) {
            Some(Some(ty @ (Ty::Number | Ty::Truth))) => Ty::Maybe(Box::new(ty.clone())),
            Some(Some(ty @ (Ty::Text | Ty::Record(_) | Ty::List(_) | Ty::Maybe(_)))) => ty.clone(),
            _ => return,
        };
        let slot = self.new_hold();
        self.emit(Inst::StoreSlot(slot, Reg::A));
        self.pending.push((slot, ty));
    }

    /// Whether `e` is a value borrowed from a table (R30): a table, or a field or item under
    /// one, or a loop variable that walks one. A callee can replace a table, so what it lends
    /// must outlive the call. A value borrowed from a local stays unretained: the caller's
    /// frame outlives the call and the callee cannot reach it.
    pub fn table_rooted(&self, e: &Expr) -> bool {
        match &e.kind {
            ExprKind::Paren(of)
            | ExprKind::FieldOf { of, .. }
            | ExprKind::ItemOf { of, .. }
            | ExprKind::Fact {
                fact: Fact::First | Fact::Last,
                of,
            } => self.table_rooted(of),
            ExprKind::InFile { name, file } => self.cx.table_slot_of(name, Some(file)).is_some(),
            ExprKind::Name(name) => match self.types.names.get(&e.id) {
                Some(NameKind::Table) => true,
                Some(NameKind::LoopVariable) => self
                    .walks
                    .get(name)
                    .is_some_and(|walk| self.table_rooted(&walk.list)),
                _ => false,
            },
            _ => false,
        }
    }

    /// Takes a reference to the borrowed value of `e`, in `a`, and keeps it to release with
    /// the other pending values, so it outlives whatever runs before then.
    pub fn hold_reference(&mut self, e: &Expr) {
        // A number or truth read from a table row that is boxed on the way is owned already.
        if self.ownership(e) != Ownership::Borrowed {
            return self.hold(e);
        }
        let ty = match self.types.expr_types.get(e.id.0 as usize) {
            Some(Some(
                ty @ (Ty::Text | Ty::Record(_) | Ty::List(_) | Ty::Table { .. } | Ty::Maybe(_)),
            )) => ty.clone(),
            _ => return,
        };
        self.take_reference(e);
        let slot = self.new_hold();
        self.emit(Inst::StoreSlot(slot, Reg::A));
        self.pending.push((slot, ty));
    }

    /// Releases every value kept since `mark`, by the descriptor of its type, and clears its
    /// slot, so a path that skipped the read (a short-circuit) releases nothing. `a` is kept.
    pub fn release_pending(&mut self, mark: usize) {
        if self.pending.len() == mark {
            return;
        }
        self.emit(Inst::Push(Reg::A));
        for (slot, ty) in self.pending.split_off(mark).into_iter().rev() {
            self.emit(Inst::LoadSlot(Reg::A, slot));
            self.release_old_ty(&ty);
            self.emit(Inst::Const(Reg::A, 0));
            self.emit(Inst::StoreSlot(slot, Reg::A));
        }
        self.emit(Inst::Pop(Reg::A));
    }

    /// Whether a frame has anything to release now: a variable that holds a block, or an owned
    /// hidden temp still live (a walked list of an enclosing loop).
    pub fn holds_blocks(&self) -> bool {
        !self.heap_slots.is_empty() || !self.pending.is_empty()
    }

    /// Releases what the frame holds before it returns (P8, P11): every live owned hidden temp,
    /// then every variable that holds a block, each by its declared type. Inputs and loop
    /// variables are not released. `a` is not kept. Slots never set hold 0, which releases
    /// nothing. `pending` is left as it is: the code after a `give` still runs on other paths.
    pub fn teardown(&mut self) {
        let temps = self.pending.clone().into_iter().rev();
        let slots: Vec<(u32, Ty)> = temps.chain(self.heap_slots.clone()).collect();
        for (slot, ty) in slots {
            self.emit(Inst::LoadSlot(Reg::A, slot));
            self.release_old_ty(&ty);
        }
    }

    /// The root of the path `e` (names, fields, items and parentheses), and whether a name holds
    /// it: a variable, a loop variable, an input or a table. A zero-input feature call is also a
    /// `Name`, and what it gives is owned, so it is not held by a name.
    pub fn walk_root<'e>(&self, e: &'e Expr) -> (&'e Expr, bool) {
        let mut root = e;
        while let ExprKind::Paren(of) | ExprKind::FieldOf { of, .. } | ExprKind::ItemOf { of, .. } =
            &root.kind
        {
            root = &**of;
        }
        let named = matches!(root.kind, ExprKind::Name(_))
            && !matches!(
                self.types.names.get(&root.id),
                Some(NameKind::FeatureCall) | None
            );
        (root, named)
    }

    /// Takes the root of a walked list that no name holds into an owned hidden temp, which the
    /// loop releases at its exit, at `stop` and in teardown (P11): a borrowed root (a field of a
    /// call result, say) is retained. Lowering the root afterwards loads the temp, and a path
    /// through it can name it as a variable. Gives the root's expression id and that name.
    pub fn hold_walk_root(&mut self, root: &Expr) -> Result<(u32, String), Diagnostic> {
        self.own(root)?;
        let held = self.new_hold();
        self.emit(Inst::StoreSlot(held, Reg::A));
        let ty = self.expr_ty(root);
        self.pending.push((held, ty.clone()));
        let name = format!("\0walk{held}");
        self.temp_roots.insert(name.clone(), (held, ty));
        self.fixed.insert(root.id.0, held);
        Ok((root.id.0, name))
    }

    /// Stores the owned value in `a` into frame `slot`, then releases what the slot held, by
    /// `target`'s declared type (P7). A number or truth slot holds no block, so it is just stored.
    pub fn replace_slot(&mut self, slot: u32, target: &Target) {
        if matches!(self.declared_ty(target), Ty::Number | Ty::Truth) {
            self.emit(Inst::StoreSlot(slot, Reg::A));
            return;
        }
        self.emit(Inst::Move {
            to: Reg::B,
            from: Reg::A,
        });
        self.emit(Inst::LoadSlot(Reg::A, slot));
        self.emit(Inst::StoreSlot(slot, Reg::B));
        self.release_old(target);
    }

    /// Releases the old value of `target`, in `a`, by the descriptor of its declared type.
    pub fn release_old(&mut self, target: &Target) {
        let ty = self.declared_ty(target);
        self.release_old_ty(&ty);
    }

    /// Releases the value in `a` by the descriptor of `ty`.
    pub(super) fn release_old_ty(&mut self, ty: &Ty) {
        let desc = self.type_desc(ty);
        self.emit(Inst::Push(Reg::A));
        self.emit(Inst::AddressOf(Reg::A, Data::Desc(desc)));
        self.emit(Inst::Push(Reg::A));
        self.emit(Inst::Const(Reg::A, i64::from(self.line)));
        self.emit(Inst::Push(Reg::A));
        self.call("release");
    }

    /// Makes the record or list of type `ty` unique (P10) by calling `routine`: `unique` with
    /// the address of the slot that holds it in `a`, or `unique_block` with the block in `a`.
    /// The block, a copy if it was shared, is left in `a`.
    pub fn unique(&mut self, ty: &Ty, routine: &str) {
        let desc = self.type_desc(ty);
        self.emit(Inst::Push(Reg::A));
        self.emit(Inst::AddressOf(Reg::A, Data::Desc(desc)));
        self.emit(Inst::Push(Reg::A));
        self.emit(Inst::Const(Reg::A, i64::from(self.line)));
        self.emit(Inst::Push(Reg::A));
        self.call(routine);
    }
}

/// The path `e` names, when it is one: a name, or a field or item of a path. The expression
/// with id `stand_in.0` is the path's root too, named `stand_in.1`.
pub(super) fn path_of(e: &Expr, stand_in: Option<(u32, &str)>) -> Option<Target> {
    if let Some((id, name)) = stand_in
        && e.id.0 == id
    {
        return Some(Target::Var(name.to_string()));
    }
    Some(match &e.kind {
        ExprKind::Paren(inner) => return path_of(inner, stand_in),
        ExprKind::Name(name) => Target::Var(name.clone()),
        ExprKind::FieldOf { field, of } => Target::Field {
            field: field.clone(),
            of: Box::new(path_of(of, stand_in)?),
        },
        ExprKind::ItemOf { position, of } => Target::Item {
            position: position.clone(),
            of: Box::new(path_of(of, stand_in)?),
        },
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use crate::ir::{Inst, Module};
    use crate::irsim::{Faults, Files, Outcome, run_with};

    /// Whether the leak check, if it spoke, found no block freed while still held.
    fn nothing_freed_held(o: &Outcome) -> bool {
        let lines = o.heap.as_deref().unwrap_or("").lines();
        lines
            .into_iter()
            .all(|l| l.ends_with(", 0 freed while still held"))
    }

    /// Runs the test build of `text` with the leak check.
    fn run_tests(text: &str) -> Outcome {
        let src = crate::source::Source::new(text);
        let program = crate::parse_source(&src).expect("parses");
        let types = crate::check::check(&program, &src).types.expect("checks");
        let m = crate::lower::lower_tests(&program, &types, &src).expect("lowers");
        let files = &mut Files::default();
        run_with(&m, "_start", b"", &[], Faults::default(), files)
    }

    /// Runs `text` with the leak check.
    fn run(text: &str) -> (Module, Outcome) {
        let src = crate::source::Source::new(text);
        let program = crate::parse_source(&src).expect("parses");
        let types = crate::check::check(&program, &src).types.expect("checks");
        let m = crate::lower::lower(&program, &types, &src).expect("lowers");
        let files = &mut Files::default();
        let o = run_with(&m, "_start", b"", &[], Faults::default(), files);
        assert_eq!(o.status, 0, "{}", String::from_utf8_lossy(&o.stderr));
        (m, o)
    }

    fn calls(m: &Module, function: &str, routine: &str) -> usize {
        let f = m.functions.iter().find(|f| f.name == function).unwrap();
        let is = |i: &&Inst| matches!(i, Inst::Call(n) if n == routine);
        f.body.iter().filter(is).count()
    }

    #[test]
    fn a_stored_text_is_retained_not_copied() {
        let (m, o) = run("feature start\n  set s to 7 as text\n  set t to s\n  show t\n");
        assert_eq!(o.stdout, b"7\n");
        assert_eq!(calls(&m, "f_start", "retain"), 1);
        assert_eq!(o.heap, None);
    }

    #[test]
    fn a_record_build_owns_a_copy_of_a_borrowed_list() {
        let text = "record Bag\n  items as list of number\n\nfeature start\n  \
                    set xs to list of 1, 2\n  set b to Bag with items xs\n  append 3 to xs\n  \
                    show b\n  show xs\n";
        let (_, o) = run(text);
        assert_eq!(
            o.stdout,
            b"Bag with items (list of 1, 2)\nlist of 1, 2, 3\n"
        );
    }

    #[test]
    fn set_x_to_x_is_safe() {
        let (_, o) = run("feature start\n  set s to 7 as text\n  set s to s\n  show s\n");
        assert_eq!(o.stdout, b"7\n");
        assert!(nothing_freed_held(&o), "{:?}", o.heap);
    }

    #[test]
    fn overwriting_a_variable_releases_the_old_value() {
        let (_, o) = run("feature start\n  set s to 7 as text\n  set s to 8 as text\n  show s\n");
        assert_eq!(o.stdout, b"8\n");
        assert_eq!(o.heap, None);
    }

    #[test]
    fn a_copied_record_keeps_its_text_after_the_original_is_released() {
        let text = "record R\n  name as text\n\nfeature start\n  set s to 7 as text\n  \
                    set q to R with name s\n  set r to q\n  set q to R with name \"z\"\n  \
                    set s to \"w\"\n  show r\n";
        let (_, o) = run(text);
        assert_eq!(o.stdout, b"R with name \"7\"\n");
        assert_eq!(o.heap, None);
    }

    const START: &str = "feature start\n  show 1\n\n";

    #[test]
    fn an_input_answer_is_owned_by_the_answers() {
        let test = "test \"t\"\n  set s to 7 as text\n  input s\n  set s to 8 as text\n  \
                    set u to 9 as text\n  ask \"q\" into a\n  expect a is \"7\"\n";
        let o = run_tests(&format!("{START}{test}"));
        assert_eq!(o.status, 0, "{}", String::from_utf8_lossy(&o.stdout));
        assert!(nothing_freed_held(&o), "{:?}", o.heap);
    }

    #[test]
    fn an_asked_answer_is_owned_by_the_variable() {
        let test = "test \"t\"\n  input 7 as text\n  ask \"q\" into a\n  set a to 8 as text\n  \
                    show a\n";
        let o = run_tests(&format!("{START}{test}"));
        assert_eq!(o.status, 0);
        assert!(nothing_freed_held(&o), "{:?}", o.heap);
    }

    #[test]
    fn a_copied_box_survives_the_original_being_overwritten() {
        let text = "record R\n  n as number or nothing\n\nfeature start\n  \
                    set q to R with n 5\n  set r to q\n  set q to R with n 6\n  \
                    set t to R with n 7\n  show r\n";
        let (_, o) = run(text);
        assert_eq!(o.stdout, b"R with n 5\n");
        assert!(nothing_freed_held(&o), "{:?}", o.heap);
    }

    #[test]
    fn set_x_to_x_is_safe_for_a_record_and_a_box() {
        let text = "record R\n  n as number or nothing\n\nfeature start\n  \
                    set r to R with n 5\n  set r to r\n  set m to nothing as number\n  \
                    set m to 4\n  set m to m\n  show r\n  show m\n";
        let (_, o) = run(text);
        assert_eq!(o.stdout, b"R with n 5\n4\n");
        assert!(nothing_freed_held(&o), "{:?}", o.heap);
    }

    #[test]
    fn setting_a_field_releases_its_old_record() {
        let text = "record Inner\n  n as number\n\nrecord Outer\n  inner as Inner\n\n\
                    feature start\n  set o to Outer with inner (Inner with n 1)\n  \
                    set inner of o to Inner with n 2\n  show o\n";
        let (_, o) = run(text);
        assert_eq!(o.stdout, b"Outer with inner (Inner with n 2)\n");
        assert_eq!(o.heap, None);
    }

    #[test]
    fn setting_through_a_loop_variable_releases_the_old_value() {
        let text = "record Inner\n  n as number\n\nrecord Outer\n  inner as Inner\n\n\
                    feature start\n  set os to list of (Outer with inner (Inner with n 1))\n  \
                    for each o in os\n    set inner of o to Inner with n 2\n  show os\n";
        let (_, o) = run(text);
        assert_eq!(o.stdout, b"list of (Outer with inner (Inner with n 2))\n");
        assert_eq!(o.heap, None);
    }

    #[test]
    fn a_verb_on_a_boxed_number_releases_the_old_box() {
        let text = "feature start\n  set m to nothing as number\n  set m to 4\n  if m is not nothing\n    add 1 to m\n  \
                    if m is not nothing\n    add 1 to m\n  show m\n";
        let (_, o) = run(text);
        assert_eq!(o.stdout, b"6\n");
        assert_eq!(o.heap, None);
    }

    #[test]
    fn a_verb_on_a_boxed_field_releases_the_old_box() {
        let text = "record R\n  n as number or nothing\n\nfeature start\n  set r to R with n 5\n  \
                    if n of r is not nothing\n    add 1 to n of r\n  \
                    if n of r is not nothing\n    add 1 to n of r\n  show r\n";
        let (_, o) = run(text);
        assert_eq!(o.stdout, b"R with n 7\n");
        assert_eq!(o.heap, None);
    }

    #[test]
    fn loading_a_table_twice_frees_the_first_rows() {
        let text = "record Row\n  n as number\n  name as text\n\ntable rows of Row in \"rows.csv\"\n\n\
                    feature start\n  load rows\n  load rows\n  clear rows\n  show count of rows\n";
        let src = crate::source::Source::new(text);
        let program = crate::parse_source(&src).expect("parses");
        let types = crate::check::check(&program, &src).types.expect("checks");
        let m = crate::lower::lower(&program, &types, &src).expect("lowers");
        let files = &mut Files::default();
        let csv = b"n,name\n1,a\n2,b\n3,c\n".to_vec();
        files.files.insert("rows.csv".to_string(), csv);
        let o = run_with(&m, "_start", b"", &[], Faults::default(), files);
        assert_eq!(o.stdout, b"0\n");
        assert_eq!(o.heap, None, "{:?}", o.heap);
    }

    #[test]
    fn asking_twice_frees_the_first_answer() {
        let test = "test \"t\"\n  input 7 as text, 8 as text\n  ask \"q\" into a\n  \
                    ask \"q\" into a\n  expect a is \"8\"\n";
        let text = format!("{START}{test}");
        let src = crate::source::Source::new(&text);
        let program = crate::parse_source(&src).expect("parses");
        let types = crate::check::check(&program, &src).types.expect("checks");
        let m = crate::lower::lower_tests(&program, &types, &src).expect("lowers");
        // The answers list keeps each answer, so the leak check cannot see a missing release;
        // each `ask` releases the text its variable held, which is 0 the first time, and the
        // teardown releases `a`.
        assert_eq!(calls(&m, "t_0", "release"), 3);
        let o = run_tests(&text);
        assert_eq!(o.status, 0, "{}", String::from_utf8_lossy(&o.stdout));
        assert!(nothing_freed_held(&o), "{:?}", o.heap);
    }

    #[test]
    fn setting_a_maybe_text_field_frees_the_old_text() {
        let text = "record T\n  s as text or nothing\n\nfeature start\n  set t to T with s (7 as text)\n  set s of t to 8 as text\n  show t\n";
        let (_, o) = run(text);
        assert_eq!(o.stdout, b"T with s \"8\"\n");
        assert_eq!(o.heap, None);
    }

    #[test]
    fn setting_a_list_field_frees_the_old_list() {
        let text = "record B\n  xs as list of number\n\nfeature start\n  set b to B with xs (list of 1, 2)\n  set xs of b to list of 3\n  show b\n";
        let (_, o) = run(text);
        assert_eq!(o.stdout, b"B with xs (list of 3)\n");
        assert_eq!(o.heap, None);
    }

    #[test]
    fn setting_a_list_item_frees_the_old_text() {
        let text = "feature start\n  set xs to list of (7 as text), (8 as text)\n  set item 1 of xs to 9 as text\n  show xs\n";
        let (_, o) = run(text);
        assert_eq!(o.stdout, b"list of \"9\", \"8\"\n");
        assert_eq!(o.heap, None);
    }

    #[test]
    fn setting_a_field_to_itself_is_safe() {
        let text = "record Inner\n  n as number\n\nrecord Outer\n  inner as Inner\n\nfeature start\n  set o to Outer with inner (Inner with n 1)\n  set inner of o to inner of o\n  show o\n";
        let (_, o) = run(text);
        assert_eq!(o.stdout, b"Outer with inner (Inner with n 1)\n");
        assert_eq!(o.heap, None);
    }

    #[test]
    fn setting_a_list_item_to_itself_is_safe() {
        let text = "feature start\n  set xs to list of 7 as text\n  set item 1 of xs to item 1 of xs\n  show xs\n";
        let (_, o) = run(text);
        assert_eq!(o.stdout, b"list of \"7\"\n");
        assert_eq!(o.heap, None);
    }

    #[test]
    fn asking_twice_in_a_real_build_frees_the_first_answer() {
        let text = "feature start\n  ask \"q\" into a\n  ask \"q\" into a\n  show a\n";
        let src = crate::source::Source::new(text);
        let program = crate::parse_source(&src).expect("parses");
        let types = crate::check::check(&program, &src).types.expect("checks");
        let m = crate::lower::lower(&program, &types, &src).expect("lowers");
        let files = &mut Files::default();
        let o = run_with(&m, "_start", b"x\ny\n", &[], Faults::default(), files);
        assert_eq!(o.status, 0, "{}", String::from_utf8_lossy(&o.stderr));
        assert_eq!(o.heap, None);
    }
}
