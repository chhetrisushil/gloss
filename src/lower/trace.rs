//! The `_start` of a trace executable: the real one without `args_check`, which a traced
//! program (it takes no flags) has no use for.
use super::path::is_v0_shape;
use super::{Context, Lowerer, Mode};
use crate::ast::print;
use crate::ast::stmt::Target;
use crate::ast::{Expr, ExprKind};
use crate::check::rules::target_text;
use crate::check::{NameKind, Ty};
use crate::diag::Diagnostic;
use crate::ir::{Data, Function, Global, Inst, IntOp, Module, Prim, Reg};
use crate::number::SCALE;
use crate::runtime::json_escape_host;
use crate::runtime::trace_state::{ESCAPING, OPEN};

/// `_start`: set up the heap, the stack and the tables, run `f_start`, flush and exit 0. The
/// events of later tasks are written around the call to `f_start`.
pub(super) fn lower_start(
    (module, mode): (&mut Module, Mode),
    context: Context,
    called: &mut Vec<String>,
) -> Function {
    let mut start = Lowerer::new((module, mode), context, (&[], &[]), Vec::new());
    for routine in ["heap_init", "stack_init", "tables_init"] {
        start.call(routine);
    }
    start.emit(Inst::Call("f_start".into()));
    start.call("flush");
    start.emit(Inst::Const(Reg::A, 0));
    start.emit(Inst::Push(Reg::A));
    start.emit(Inst::System(Prim::Exit));
    let (slots, body) = start.finish(called);
    Function {
        name: "_start".into(),
        params: 0,
        slots,
        body,
    }
}

/// A field or an item a `set` event names: the list or variable `name`, the slot holding the
/// whole item number, the field, and the slot holding the cell's address. A path that is not
/// one of the v0 shapes names itself by `target` instead of an item and a field.
pub(super) struct Cell<'a> {
    pub name: String,
    pub item: Option<u32>,
    pub field: Option<&'a str>,
    pub target: Option<String>,
    /// The slots holding the whole number of each item step of `target`, outermost first.
    pub steps: Vec<u32>,
    pub at: u32,
}

impl<'a> Cell<'a> {
    /// The cell `target` names. A v0 shape (a field of a record variable, an item, or a field
    /// of an item) has its whole item number in slot `item` and its field; any other path has
    /// its text as the `target`.
    pub fn of(
        (target, name): (&'a Target, String),
        (item, steps): (Option<u32>, Vec<u32>),
        at: u32,
    ) -> Self {
        if !is_v0_shape(target) {
            let target = Some(target_text(target));
            return Cell {
                name,
                item: None,
                field: None,
                target,
                steps,
                at,
            };
        }
        let field = match target {
            Target::Field { field, .. } => Some(field.as_str()),
            _ => None,
        };
        Cell {
            name,
            item,
            field,
            target: None,
            steps: Vec::new(),
            at,
        }
    }
}

/// What the writers of a `set` event differ in: the keys after `name`, the slot `from` is read
/// from, and the made flag that guards it (a variable's first set has no `from`).
struct SetPieces<'a> {
    name: &'a str,
    item: Option<u32>,
    field: Option<&'a str>,
    target: Option<&'a str>,
    steps: &'a [u32],
    old: u32,
    made: Option<u32>,
}

/// The helpers that frame a trace event: `{"line":L,"event":"K"`, then `,"key":value` pieces,
/// then `}` and a newline. Each emits nothing outside a trace build, and clobbers `a` and `b`:
/// a caller keeps its values in hidden slots (`new_temp`). Every helper needs `ESCAPING` at 0
/// (the fixed pieces and quotes would be escaped otherwise).
impl Lowerer<'_> {
    /// Writes a fixed piece, escaped by the compiler, through `out_text`.
    pub(super) fn ev_raw(&mut self, piece: &str) {
        if self.mode == Mode::Trace {
            self.push_text(piece.as_bytes());
            self.call("out_text");
        }
    }

    /// Writes `{"line":L,"event":"kind"`.
    pub fn ev_open(&mut self, line: u32, kind: &str) {
        let kind = json_escape_host(kind);
        let source = match &self.cx.units[self.cx.unit].path {
            Some(path) if self.cx.unit != 0 => format!(",\"source\":\"{path}\""),
            _ => String::new(),
        };
        self.ev_raw(&format!("{{\"line\":{line}{source},\"event\":\"{kind}\""));
    }

    /// Writes `,"key":`.
    pub fn ev_key(&mut self, key: &str) {
        self.ev_raw(&format!(",\"{}\":", json_escape_host(key)));
    }

    /// Writes `s` as a JSON string, with its quotes, escaped by the compiler.
    pub fn ev_fixed_text(&mut self, s: &str) {
        self.ev_raw(&format!("\"{}\"", json_escape_host(s)));
    }

    /// Writes the value in `slot`, of type `ty`, as a typed JSON value (`json_value`).
    pub fn ev_value_from_slot(&mut self, slot: u32, ty: &Ty) {
        if self.mode == Mode::Trace {
            self.emit(Inst::LoadSlot(Reg::A, slot));
            self.emit(Inst::Push(Reg::A));
            let desc = self.type_desc(ty);
            self.emit(Inst::AddressOf(Reg::A, Data::Desc(desc)));
            self.emit(Inst::Push(Reg::A));
            self.emit(Inst::Const(Reg::A, self.line_const()));
            self.emit(Inst::Push(Reg::A));
            self.call("json_value");
        }
    }

    /// Writes the text in `slot` as a JSON string, with its quotes (`json_text`).
    pub fn ev_text_from_slot(&mut self, slot: u32) {
        if self.mode == Mode::Trace {
            self.emit(Inst::LoadSlot(Reg::A, slot));
            self.emit(Inst::Push(Reg::A));
            self.call("json_text");
        }
    }

    /// Writes the whole number in `slot` in decimal (`json_int`).
    pub fn ev_int_from_slot(&mut self, slot: u32) {
        if self.mode == Mode::Trace {
            self.emit(Inst::LoadSlot(Reg::A, slot));
            self.emit(Inst::Push(Reg::A));
            self.call("json_int");
        }
    }

    /// Writes `,"positions":[N,…]` from the slots `steps`, or nothing when there are none.
    fn ev_positions(&mut self, steps: &[u32]) {
        if steps.is_empty() {
            return;
        }
        self.ev_key("positions");
        for (i, slot) in steps.iter().enumerate() {
            self.ev_raw(if i == 0 { "[" } else { "," });
            self.ev_int_from_slot(*slot);
        }
        self.ev_raw("]");
    }

    /// Writes `}` and a newline.
    pub fn ev_close(&mut self) {
        self.ev_raw("}\n");
    }

    /// Writes the `set` event of variable `name`, whose new value is in `a`, before the
    /// caller stores it: `from` is read from the variable's slot, which still holds the old
    /// value, and only when the made flag is 1, or always for `from_always` (an `add` or the
    /// like, whose variable exists) (D44). Sets the flag; leaves the value in `a`.
    pub(super) fn set_event(&mut self, line: u32, name: &str, from_always: bool) {
        let ty = self.vars[name].clone();
        let new = self.new_temp();
        self.emit(Inst::StoreSlot(new, Reg::A));
        let pieces = SetPieces {
            name,
            item: None,
            field: None,
            target: None,
            steps: &[],
            old: self.slots[name],
            made: (!from_always).then(|| self.made[name]),
        };
        self.write_set(line, &pieces, new, &ty);
        self.set_made(name);
        self.emit(Inst::LoadSlot(Reg::A, new));
    }

    /// Writes the `set` event of `cell`, a field or an item that exists, whose new value of
    /// type `ty` is in `a`, before the caller stores it: `from` is read from the cell's
    /// address, which still holds the old value. Leaves the value in `a`.
    pub(super) fn cell_set_event(&mut self, cell: &Cell, ty: &Ty) {
        let (new, old) = (self.new_temp(), self.new_temp());
        self.emit(Inst::StoreSlot(new, Reg::A));
        self.emit(Inst::LoadSlot(Reg::A, cell.at));
        self.emit(Inst::Load {
            to: Reg::A,
            base: Reg::A,
            offset: 0,
        });
        self.emit(Inst::StoreSlot(old, Reg::A));
        let pieces = SetPieces {
            name: &cell.name,
            item: cell.item,
            field: cell.field,
            target: cell.target.as_deref(),
            steps: &cell.steps,
            old,
            made: None,
        };
        self.write_set(self.line, &pieces, new, ty);
        self.emit(Inst::LoadSlot(Reg::A, new));
    }

    /// Writes one `set` event: `name`, the `item` and `field` keys when there are any, `from`
    /// (the value in slot `pieces.old`, left out while the made flag in `pieces.made` is 0),
    /// then `to` from slot `new`.
    fn write_set(&mut self, line: u32, pieces: &SetPieces, new: u32, ty: &Ty) {
        self.ev_open(line, "set");
        self.ev_key("name");
        self.ev_fixed_text(pieces.name);
        if let Some(target) = pieces.target {
            self.ev_key("target");
            self.ev_fixed_text(target);
            self.ev_positions(pieces.steps);
        }
        if let Some(index) = pieces.item {
            self.ev_key("item");
            self.ev_int_from_slot(index);
        }
        if let Some(field) = pieces.field {
            self.ev_key("field");
            self.ev_fixed_text(field);
        }
        let first = pieces.made.map(|flag| {
            let first = self.new_label();
            self.emit(Inst::LoadSlot(Reg::A, flag));
            self.jump_if_a_is(0, first);
            first
        });
        self.ev_key("from");
        self.ev_value_from_slot(pieces.old, ty);
        if let Some(first) = first {
            self.emit(Inst::Mark(first));
        }
        self.ev_key("to");
        self.ev_value_from_slot(new, ty);
        self.ev_close();
    }

    /// Writes the `set` event of an `append` to `name`, whose list is in slot `list` and whose
    /// pushed item of type `ty` is in slot `item`: `"item"` is the new count, and only the new
    /// item is written, never the whole list (D44). A list below the variable is named by its
    /// path, `target`.
    pub(super) fn append_event(
        &mut self,
        (name, target): (&str, Option<&str>),
        steps: &[u32],
        (list, item): (u32, u32),
        ty: &Ty,
    ) {
        let count = self.new_temp();
        self.emit(Inst::LoadSlot(Reg::A, list));
        self.emit(Inst::Load {
            to: Reg::A,
            base: Reg::A,
            offset: 0,
        });
        self.emit(Inst::StoreSlot(count, Reg::A));
        self.ev_open(self.line, "set");
        self.ev_key("name");
        self.ev_fixed_text(name);
        if let Some(target) = target {
            self.ev_key("target");
            self.ev_fixed_text(target);
            self.ev_positions(steps);
        }
        self.ev_key("item");
        self.ev_int_from_slot(count);
        self.ev_key("to");
        self.ev_value_from_slot(item, ty);
        self.ev_close();
    }

    /// The name a trace event gives table `index`: bare in the main file, `NAME of PATH` in a
    /// used one.
    fn table_shown(&self, index: usize) -> String {
        let (unit, table) = self.cx.tables[index];
        let path = self.cx.units[unit].path.as_deref();
        match path.filter(|_| unit != 0) {
            None => table.name.clone(),
            Some(path) => {
                let key = format!("{path}/{}", table.name);
                crate::program::shown(&key, None, self.cx.main)
            }
        }
    }

    /// The name a trace event gives the root of `target`: a table as `file` events name it, a
    /// variable bare.
    pub(super) fn root_shown(&self, target: &Target) -> String {
        let table = match target {
            Target::Var(name) => self.table_index(name),
            Target::InFile { name, file } => self.cx.table_slot_of(name, Some(file)),
            Target::Field { of, .. } | Target::Item { of, .. } => {
                return self.root_shown(of);
            }
        };
        table.map_or_else(|| target.root().to_string(), |i| self.table_shown(i))
    }

    /// Writes the `file` event of `action` on table `index`, once it has succeeded: the table's
    /// name, its file's display name and the row count read from the table's list. A `load` also
    /// carries the loaded rows as `values`, a list of the table's record.
    pub(super) fn file_event(&mut self, index: usize, action: &str) {
        if self.mode != Mode::Trace {
            return;
        }
        let (unit, table) = self.cx.tables[index];
        let (path, record) = (
            crate::permissions::display_name(&table.path),
            self.cx
                .record_key(unit, &table.record, table.record_file.as_deref()),
        );
        let rows = self.new_temp();
        self.load_table(index);
        self.emit(Inst::Load {
            to: Reg::A,
            base: Reg::A,
            offset: 0,
        });
        self.emit(Inst::StoreSlot(rows, Reg::A));
        let list = (action == "load").then(|| {
            let list = self.new_temp();
            self.load_table(index);
            self.emit(Inst::StoreSlot(list, Reg::A));
            list
        });
        self.ev_open(self.line, "file");
        self.ev_key("table");
        self.ev_fixed_text(&self.table_shown(index));
        self.ev_key("file");
        self.ev_fixed_text(&path);
        self.ev_key("action");
        self.ev_fixed_text(action);
        self.ev_key("rows");
        self.ev_int_from_slot(rows);
        if let Some(list) = list {
            let ty = Ty::List(Box::new(Ty::Record(record)));
            self.ev_key("values");
            self.ev_value_from_slot(list, &ty);
        }
        self.ev_close();
    }

    /// Writes the `check` event of `cond`, whose truth is in `a`: the condition's text, the
    /// variables and field reads it names read again now (a plain load, never a call or an
    /// item, so nothing runs twice or fails), and the result. Leaves the truth in `a`.
    pub(super) fn check_event(&mut self, cond: &Expr) -> Result<(), Diagnostic> {
        let truth = self.new_temp();
        self.emit(Inst::StoreSlot(truth, Reg::A));
        let mut named = Vec::new();
        self.condition_values(cond, &mut named);
        let mut values = Vec::new();
        for (text, e) in named {
            let ty = self.types.expr_types[e.id.0 as usize]
                .clone()
                .expect("the checker typed a name it accepted");
            self.expr(e)?;
            let slot = self.new_temp();
            self.emit(Inst::StoreSlot(slot, Reg::A));
            values.push((text, slot, ty));
        }
        self.ev_open(cond.line, "check");
        self.ev_key("condition");
        self.ev_fixed_text(&print::expr(cond));
        self.ev_raw(",\"values\":{");
        for (i, (text, slot, ty)) in values.iter().enumerate() {
            let comma = if i == 0 { "" } else { "," };
            self.ev_raw(&format!("{comma}\"{}\":", json_escape_host(text)));
            self.ev_value_from_slot(*slot, ty);
        }
        self.ev_raw("}");
        self.ev_key("result");
        let (no, end) = (self.new_label(), self.new_label());
        self.emit(Inst::LoadSlot(Reg::A, truth));
        self.jump_if_a_is(0, no);
        self.ev_fixed_text("yes");
        self.emit(Inst::Jump(end));
        self.emit(Inst::Mark(no));
        self.ev_fixed_text("no");
        self.emit(Inst::Mark(end));
        self.ev_close();
        self.emit(Inst::LoadSlot(Reg::A, truth));
        Ok(())
    }

    /// The variables, loop variables, inputs and field reads of them that `e` names, each
    /// once by printed form, in order of first appearance. Only the position of an item is
    /// looked into (the item and its list are not values); a list or a table is never one
    /// (it would be written whole at every check); the root of a field read is not either.
    fn condition_values<'e>(&self, e: &'e Expr, out: &mut Vec<(String, &'e Expr)>) {
        let plain = |x: &Expr| {
            let whole = matches!(
                self.types.expr_types[x.id.0 as usize],
                Some(Ty::List(_) | Ty::Table { .. })
            );
            matches!(x.kind, ExprKind::Name(_))
                && !whole
                && matches!(
                    self.types.names.get(&x.id),
                    Some(NameKind::Variable | NameKind::LoopVariable | NameKind::Input)
                )
        };
        let read = match &e.kind {
            ExprKind::ItemOf { position, .. } => {
                self.condition_values(position, out);
                return;
            }
            ExprKind::Name(_) => plain(e),
            ExprKind::FieldOf { of, .. } if plain(of) => true,
            _ => false,
        };
        if read {
            // A read through `nothing` would load through 0 (F6), so the event leaves it out.
            if !self.reads_through_nothing(e) {
                let text = print::expr(e);
                if !out.iter().any(|(t, _)| *t == text) {
                    out.push((text, e));
                }
            }
            return;
        }
        for child in crate::ast::walk::children(e) {
            self.condition_values(child, out);
        }
    }

    /// Whether reading `e` goes through a `T or nothing`: it holds an expression the checker
    /// narrowed (it is not nothing only where a check proved it), or it is a field of one.
    /// `of_maybe` is defensive: the checker already refuses a field read through an un-narrowed
    /// `T or nothing`. `narrowed(e)` deliberately leaves out values narrowed by an enclosing
    /// `if`, which would be safe to read, for simplicity.
    fn reads_through_nothing(&self, e: &Expr) -> bool {
        let of_maybe = matches!(&e.kind, ExprKind::FieldOf { of, .. }
            if matches!(self.types.expr_types[of.id.0 as usize], Some(Ty::Maybe(_))));
        let narrowed = |x: &Expr| self.types.narrowed.contains(&x.id);
        of_maybe || narrowed(e) || crate::ast::walk::children(e).into_iter().any(narrowed)
    }

    /// A hidden slot for a loop's turn number in a trace build (none otherwise, so a real
    /// build gains no slot).
    pub(super) fn begin_turns(&mut self) -> Option<u32> {
        (self.mode == Mode::Trace).then(|| self.new_temp())
    }

    /// Writes the `loop` event of the `for each` on `line`: the loop variable `var` of type
    /// `ty`, whose value is in slot `value`, and the turn number held in slot `turn`.
    /// `steps` holds the whole position of each item step of the walked list's path (see
    /// `walk_positions`).
    pub(super) fn loop_event(
        &mut self,
        line: u32,
        var: &str,
        ty: &Ty,
        (turn, value): (u32, u32),
        steps: &[u32],
    ) {
        self.ev_open(line, "loop");
        self.ev_key("name");
        self.ev_fixed_text(var);
        self.ev_key("turn");
        self.ev_int_from_slot(turn);
        self.ev_positions(steps);
        self.ev_key("value");
        self.ev_value_from_slot(value, ty);
        self.ev_close();
    }

    /// In a trace build, when `list` is a path (a name, a field of a path or an item of a path)
    /// with item steps: works out each step's whole position once, outermost first, into hidden
    /// slots that live as long as the loop's statement. They are read from the slots `fix_walk`
    /// fixed (or the literal), so they are the positions the walk uses, and a later change to a
    /// variable in a position does not change them. Gives no slots in any other case.
    pub(super) fn walk_positions(&mut self, list: &Expr) -> Result<Vec<u32>, Diagnostic> {
        if self.mode != Mode::Trace || !self.walk_root(list).1 {
            return Ok(Vec::new());
        }
        let mut positions = Vec::new();
        let mut at = list;
        while let ExprKind::Paren(of) | ExprKind::FieldOf { of, .. } | ExprKind::ItemOf { of, .. } =
            &at.kind
        {
            if let ExprKind::ItemOf { position, .. } = &at.kind {
                positions.push(&**position);
            }
            at = &**of;
        }
        let mut slots = Vec::new();
        for position in positions.into_iter().rev() {
            self.expr(position)?;
            self.emit(Inst::Const(Reg::B, SCALE));
            self.emit(Inst::Int(IntOp::Div));
            let slot = self.new_temp();
            self.emit(Inst::StoreSlot(slot, Reg::A));
            slots.push(slot);
        }
        Ok(slots)
    }

    /// Writes the `enter` event of a call of `feature` whose input values are in the slots
    /// `held`, then pushes them for the call.
    pub(super) fn enter_event(&mut self, key: &str, held: &[u32]) {
        let names = self.types.features[key].inputs.clone();
        let shown = crate::program::shown(key, None, self.cx.main);
        self.ev_open(self.line, "enter");
        self.ev_key("feature");
        self.ev_fixed_text(&shown);
        self.ev_raw(",\"inputs\":{");
        for (i, ((name, ty), slot)) in names.iter().zip(held).enumerate() {
            let comma = if i == 0 { "" } else { "," };
            self.ev_raw(&format!("{comma}\"{}\":", json_escape_host(name)));
            self.ev_value_from_slot(*slot, ty);
        }
        self.ev_raw("}");
        self.ev_close();
        for slot in held {
            self.emit(Inst::LoadSlot(Reg::A, *slot));
            self.emit(Inst::Push(Reg::A));
        }
    }

    /// Writes the `leave` event of a call of `feature` that returned, its result in `a`
    /// (left there; the event has no `result` when the feature gives nothing).
    pub(super) fn leave_event(&mut self, key: &str) {
        let ty = self.types.features[key].result.clone();
        let shown = crate::program::shown(key, None, self.cx.main);
        let slot = (ty != Ty::NoValue).then(|| self.new_temp());
        if let Some(slot) = slot {
            self.emit(Inst::StoreSlot(slot, Reg::A));
        }
        self.ev_open(self.line, "leave");
        self.ev_key("feature");
        self.ev_fixed_text(&shown);
        if let Some(slot) = slot {
            self.ev_key("result");
            self.ev_value_from_slot(slot, &ty);
        }
        self.ev_close();
        if let Some(slot) = slot {
            self.emit(Inst::LoadSlot(Reg::A, slot));
        }
    }

    /// Sets `name`'s made flag (see `Lowerer::made`); clobbers `a`.
    pub(super) fn set_made(&mut self, name: &str) {
        if let Some(&flag) = self.made.get(name) {
            self.emit(Inst::Const(Reg::A, 1));
            self.emit(Inst::StoreSlot(flag, Reg::A));
        }
    }

    /// Sets the `ESCAPING` word: text entering the output buffer is escaped while it is 1.
    pub(super) fn set_escaping(&mut self, on: bool) {
        self.set_trace_word(ESCAPING, on);
    }

    /// Sets the `OPEN` word: a `show` event is open while it is 1.
    pub(super) fn set_open(&mut self, on: bool) {
        self.set_trace_word(OPEN, on);
    }

    /// Stores 0 or 1 in the trace state at byte `offset`, in the way `store_line` stores the
    /// line: a few instructions inline, where a runtime helper would be a call and a routine
    /// for each of two words.
    fn set_trace_word(&mut self, offset: i32, on: bool) {
        if self.mode == Mode::Trace {
            self.emit(Inst::Const(Reg::A, i64::from(on)));
            self.emit(Inst::AddressOf(Reg::B, Data::Global(Global::TraceState)));
            self.emit(Inst::Store {
                base: Reg::B,
                offset,
                from: Reg::A,
            });
        }
    }
}
