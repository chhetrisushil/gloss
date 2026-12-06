use super::Parser;
use crate::ast::program::*;
use crate::ast::stmt::{Note, StmtKind};
use crate::diag::Diagnostic;
use crate::lexer::{Kw, Tok, Token};
use crate::source::Source;

/// Parses a whole program from its tokens.
pub fn parse(toks: &[Token], src: &Source) -> Result<Program, Diagnostic> {
    parse_from(toks, src, 0).map(|(program, _)| program)
}

/// Parses a whole program whose expression ids start at `first_id`; also returns the next free id.
pub fn parse_from(
    toks: &[Token],
    src: &Source,
    first_id: u32,
) -> Result<(Program, u32), Diagnostic> {
    let mut parser = Parser::starting_at(toks, src, first_id);
    if parser.peek() == Some(&Tok::Indent) {
        return Err(parser.err("The first line of a program cannot be indented"));
    }
    let mut items = Vec::new();
    while is_note(parser.peek()) {
        items.push(parser.parse_item()?);
    }
    let mut uses = Vec::new();
    while parser.peek() == Some(&Tok::Kw(Kw::Use)) {
        uses.push(parser.use_line()?);
    }
    let leading = if uses.is_empty() { 0 } else { items.len() };
    while parser.peek().is_some() {
        items.push(parser.parse_item()?);
    }
    let program = Program {
        uses,
        leading,
        items,
    };
    Ok((program, parser.next_id))
}

/// A note token's text, borrowed from the token.
enum NoteTok<'a> {
    Line(&'a str),
    Block(&'a [String]),
}

/// The note a token is, borrowed: the one list of note kinds.
fn note_tok(tok: Option<&Tok>) -> Option<NoteTok<'_>> {
    match tok {
        Some(Tok::Note(text)) => Some(NoteTok::Line(text)),
        Some(Tok::NoteBlock(lines)) => Some(NoteTok::Block(lines)),
        _ => None,
    }
}

/// The note a token is, as an owned `Note`.
fn note_of(tok: Option<&Tok>) -> Option<Note> {
    note_tok(tok).map(|note| match note {
        NoteTok::Line(text) => Note::Line(text.to_string()),
        NoteTok::Block(lines) => Note::Block(lines.to_vec()),
    })
}

/// Whether a token is a note; copies no text.
fn is_note(tok: Option<&Tok>) -> bool {
    note_tok(tok).is_some()
}

impl Parser<'_> {
    fn use_line(&mut self) -> Result<UseDecl, Diagnostic> {
        let line = self.line();
        self.pos += 1;
        let Some(Tok::Text(path)) = self.peek().cloned() else {
            let msg = "use needs a file in quotes, as in use \"reports.gloss\"";
            return Err(self.err(msg));
        };
        self.pos += 1;
        self.end_line()?;
        Ok(UseDecl { line, path })
    }

    fn parse_item(&mut self) -> Result<Item, Diagnostic> {
        let line = self.line();
        if let Some(note) = self.eat_note()? {
            let attached = self.toks.get(self.pos).is_some_and(|t| !t.blank_before);
            return Ok(Item::Note {
                line,
                note,
                attached,
            });
        }
        if self.peek() == Some(&Tok::Kw(Kw::Use)) {
            let msg = "use lines come before records, tables, features and tests";
            return Err(self.err(msg));
        }
        let word = match self.peek() {
            Some(Tok::Kw(k @ (Kw::Record | Kw::Table | Kw::Feature | Kw::Test))) => *k,
            _ => {
                let all = "Only record, table, feature, test and note can start a line";
                return Err(self.err(format!("{all} at the top level")));
            }
        };
        self.pos += 1;
        Ok(match word {
            Kw::Record => Item::Record(self.record(line)?),
            Kw::Table => Item::Table(self.table(line)?),
            Kw::Feature => Item::Feature(self.feature(line)?),
            _ => Item::Test(self.test(line)?),
        })
    }

    /// Consumes a note and the end of its line, if one is next.
    fn eat_note(&mut self) -> Result<Option<Note>, Diagnostic> {
        let Some(note) = note_of(self.peek()) else {
            return Ok(None);
        };
        self.pos += 1;
        // The lexer always follows a note with a Newline, so this error is only defensive.
        self.end_line()?;
        Ok(Some(note))
    }

    fn end_line(&mut self) -> Result<(), Diagnostic> {
        match self.peek() {
            Some(Tok::Newline) => self.pos += 1,
            None => {}
            Some(other) => {
                return Err(self.err(format!("Unexpected {other} at the end of the line")));
            }
        }
        Ok(())
    }

    fn record(&mut self, line: u32) -> Result<RecordDecl, Diagnostic> {
        let name = self.record_name("record")?;
        self.open_block("record")?;
        let mut entries = Vec::new();
        while !matches!(self.peek(), Some(Tok::Dedent) | None) {
            let blank_before = self.toks.get(self.pos).is_some_and(|t| t.blank_before);
            if let Some(note) = self.eat_note()? {
                entries.push(RecordEntry::Note(note, blank_before));
                continue;
            }
            let line = self.line();
            let name = self.parse_name("a field")?;
            self.expect_word("a field", Kw::As)?;
            let ty = self.parse_type()?;
            self.end_line()?;
            let field = FieldDecl {
                line,
                name,
                ty,
                blank_before,
            };
            entries.push(RecordEntry::Field(field));
        }
        self.close_block();
        if !entries.iter().any(|e| matches!(e, RecordEntry::Field(_))) {
            let problem = format!("record {name} needs at least one field under it");
            return Err(Diagnostic::error(self.src, line, problem));
        }
        Ok(RecordDecl {
            line,
            name,
            entries,
        })
    }

    fn table(&mut self, line: u32) -> Result<TableDecl, Diagnostic> {
        let name = self.parse_name("table")?;
        self.expect_word("table", Kw::Of)?;
        let record = self.record_name("table")?;
        let record_file = self.eat_of_file();
        self.expect_word("table", Kw::In)?;
        let Some(Tok::Text(path)) = self.peek().cloned() else {
            return Err(self.table_path_error(&name));
        };
        self.pos += 1;
        self.end_line()?;
        Ok(TableDecl {
            line,
            name,
            record,
            record_file,
            path,
        })
    }

    /// Quotes the word that stands where the file name belongs, or, when there
    /// is none, a file name made from the table's own name.
    fn table_path_error(&self, name: &str) -> Diagnostic {
        let Some(found) = self.peek().filter(|t| **t != Tok::Newline) else {
            let example = self.example_line(self.pos, &format!("\"{name}.csv\""), false);
            return self.err(format!(
                "table needs a file name in quotes, as in {example}"
            ));
        };
        let example = self.example_line(self.pos, &format!("\"{found}\""), true);
        let problem = "The file name is written in quotes";
        self.err(problem).suggest(example)
    }

    fn feature(&mut self, line: u32) -> Result<FeatureDecl, Diagnostic> {
        let name = match self.peek().cloned() {
            Some(Tok::RecordName(wrong)) => {
                let lowered = wrong.to_lowercase().chars().next().into_iter();
                let fixed: String = lowered.chain(wrong.chars().skip(1)).collect();
                let example = self.example_line(self.pos, &fixed, true);
                let problem = "Feature names start with a lowercase letter";
                return Err(self.err(problem).suggest(example));
            }
            _ => self.parse_name("feature")?,
        };
        self.open_block("feature")?;
        let (mut needs, mut body) = (Vec::new(), Vec::new());
        let mut notes_before_needs = 0;
        while !matches!(self.peek(), Some(Tok::Dedent) | None) {
            if self.peek() != Some(&Tok::Kw(Kw::Needs)) {
                body.push(self.parse_stmt()?);
                continue;
            }
            let only_notes = body.iter().all(|s| matches!(s.kind, StmtKind::Note(_)));
            if !only_notes || !needs.is_empty() {
                return Err(self.err("needs must be the first line of a feature"));
            }
            self.pos += 1;
            notes_before_needs = body.len();
            if matches!(self.peek(), Some(Tok::Newline) | None) {
                return Err(self.err("needs must name at least one input"));
            }
            needs = self.inputs()?;
        }
        self.close_block();
        if body.is_empty() {
            let problem = format!("feature {name} needs at least one statement under it");
            return Err(Diagnostic::error(self.src, line, problem));
        }
        Ok(FeatureDecl {
            line,
            name,
            needs,
            notes_before_needs,
            body,
        })
    }

    /// The error for an input written without `as`, worded from the input's own name.
    fn input_needs_as(&self, name: &str) -> Diagnostic {
        if matches!(self.peek(), Some(Tok::Newline) | None) {
            return self.err(format!("{name} needs as and a type after it"));
        }
        let example = self.fixed_line("as");
        self.err(format!("{name} needs as, as in {example}"))
    }

    fn inputs(&mut self) -> Result<Vec<InputDecl>, Diagnostic> {
        let mut inputs = Vec::new();
        loop {
            let line = self.line();
            let name = self.parse_name("needs")?;
            if !self.eat_kw(Kw::As) {
                return Err(self.input_needs_as(&name));
            }
            if matches!(self.peek(), Some(Tok::Newline) | None) {
                return Err(self.err(format!("{name} needs a type after as")));
            }
            let ty = self.parse_type()?;
            inputs.push(InputDecl { line, name, ty });
            if !self.eat_sym(crate::lexer::Sym::Comma) {
                break;
            }
        }
        self.end_line()?;
        Ok(inputs)
    }

    fn test(&mut self, line: u32) -> Result<TestDecl, Diagnostic> {
        let title = self.peek().cloned();
        let Some(Tok::Text(title)) = title.filter(|t| *t != Tok::Text(String::new())) else {
            if self.peek() == Some(&Tok::Text(String::new())) {
                return Err(self.err("A test title is a sentence in quotes"));
            }
            let rest = self.toks[self.pos..]
                .iter()
                .take_while(|t| t.tok != Tok::Newline)
                .map(|t| t.tok.to_string())
                .collect::<Vec<_>>();
            let problem = self.err("A test title is a sentence in quotes");
            if rest.is_empty() {
                return Err(problem);
            }
            return Err(problem.suggest(format!("test \"{}\"", rest.join(" "))));
        };
        self.pos += 1;
        let body = self.parse_block("test")?;
        Ok(TestDecl { line, title, body })
    }

    /// A capitalised name; a lowercase one is answered with the capitalised form.
    fn record_name(&mut self, verb: &str) -> Result<String, Diagnostic> {
        match self.peek().cloned() {
            Some(Tok::RecordName(name)) => {
                self.pos += 1;
                Ok(name)
            }
            Some(Tok::Name(wrong)) => {
                let first = wrong.chars().next().map(|c| c.to_ascii_uppercase());
                let fixed: String = first.into_iter().chain(wrong.chars().skip(1)).collect();
                let example = self.example_line(self.pos, &fixed, true);
                let problem = "Record names start with a capital letter";
                Err(self.err(problem).suggest(example))
            }
            _ => Err(self.err(format!("{verb} needs a record name after it"))),
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::ast::program::*;
    use crate::ast::stmt::Note;
    use crate::ast::{ItemType, PlainType, Type};
    use crate::source::Source;
    use crate::testing::expenses;

    fn parse(t: &str) -> Result<Program, crate::diag::Diagnostic> {
        crate::parse_source(&Source::new(t))
    }

    #[test]
    fn parse_from_starts_ids_where_told_and_returns_the_next() {
        let src = Source::new("feature f\n  give 1\n");
        let toks = crate::lexer::lex(&src).unwrap();
        let (_, next) = super::parse_from(&toks, &src, 0).unwrap();
        assert!(next > 0);
        let (program, after) = super::parse_from(&toks, &src, 10).unwrap();
        assert_eq!(after, 10 + next);
        assert!(format!("{program:?}").contains("ExprId(10)"));
    }

    #[test]
    fn use_lines_parse_in_order() {
        let p = parse("use \"a.gloss\"\nuse \"b/c.gloss\"\nfeature start\n  show 1\n").unwrap();
        let uses: Vec<_> = p.uses.iter().map(|u| (u.line, u.path.as_str())).collect();
        assert_eq!(uses, [(1, "a.gloss"), (2, "b/c.gloss")]);
        assert_eq!((p.leading, p.items.len()), (0, 1));
    }

    #[test]
    fn notes_may_come_before_use_lines() {
        let p = parse("note hi\nuse \"a.gloss\"\nfeature start\n  show 1\n").unwrap();
        assert_eq!((p.leading, p.uses.len(), p.items.len()), (1, 1, 2));
        let p = parse("note hi\nfeature start\n  show 1\n").unwrap();
        assert_eq!((p.leading, p.uses.len()), (0, 0));
    }

    const USE_ORDER: &str = "use lines come before records, tables, features and tests";

    #[test]
    fn a_use_after_a_feature_is_an_error() {
        let e = parse("feature start\n  show 1\nuse \"a.gloss\"\n").unwrap_err();
        assert_eq!(e.render(), format!("line 3: use \"a.gloss\". {USE_ORDER}."));
    }

    #[test]
    fn a_use_after_a_record_or_a_table_is_an_error() {
        let r = "record R\n  a as text\nuse \"a.gloss\"\n";
        let t = "table t of R in \"x.csv\"\nuse \"a.gloss\"\n";
        for (src, line) in [(r, 3), (t, 2)] {
            let e = parse(src).unwrap_err();
            let want = format!("line {line}: use \"a.gloss\". {USE_ORDER}.");
            assert_eq!(e.render(), want);
        }
    }

    #[test]
    fn trailing_text_on_a_use_line_is_an_error() {
        let e = parse("use \"a.gloss\" x\n").unwrap_err();
        assert_eq!(e.problem, "Unexpected x at the end of the line");
    }

    #[test]
    fn a_note_between_use_lines_ends_the_use_block() {
        let e = parse("use \"a.gloss\"\nnote x\nuse \"b.gloss\"\n").unwrap_err();
        assert_eq!(e.render(), format!("line 3: use \"b.gloss\". {USE_ORDER}."));
    }

    #[test]
    fn a_use_without_quotes_is_an_error() {
        let e = parse("use reports.gloss\nfeature start\n  show 1\n").unwrap_err();
        let want =
            "line 1: use reports.gloss. use needs a file in quotes, as in use \"reports.gloss\".";
        assert_eq!(e.render(), want);
    }

    #[test]
    fn records() {
        let p = parse("record S\n  name as text\n  n as truth\nrecord T\n  a as number\n").unwrap();
        assert_eq!(p.items.len(), 2);
        let r = p.records().next().unwrap();
        assert_eq!((r.line, r.name.as_str()), (1, "S"));
        let fields: Vec<_> = r.fields().map(|f| (f.line, f.name.as_str())).collect();
        assert_eq!(fields, [(2, "name"), (3, "n")]);
    }

    #[test]
    fn notes_at_the_top_and_in_records() {
        let text = "note a\nnote b\nrecord S\n  note the name\n  name as text\n\nnote c\n\nrecord T\n  n as truth\n";
        let p = parse(text).unwrap();
        assert_eq!(p.items.len(), 5);
        let attached = |i: usize| match &p.items[i] {
            Item::Note { attached, .. } => *attached,
            other => panic!("not a note: {other:?}"),
        };
        assert!(attached(0) && attached(1));
        assert!(!attached(3));
        let r = p.records().next().unwrap();
        assert_eq!(r.entries.len(), 2);
        assert_eq!(
            r.entries[0],
            RecordEntry::Note(Note::Line("the name".into()), false)
        );
        assert!(matches!(p.items[3], Item::Note { line: 7, .. }));
    }

    #[test]
    fn a_table_may_hold_another_files_record() {
        let p = parse("table expenses of Expense of models.gloss in \"expenses.csv\"\n").unwrap();
        let t = p.tables().next().unwrap();
        assert_eq!(t.record, "Expense");
        assert_eq!(t.record_file.as_deref(), Some("models.gloss"));
        assert_eq!(t.path, "expenses.csv");
        let p = parse("table s of S in \"s.csv\"\n").unwrap();
        assert_eq!(p.tables().next().unwrap().record_file, None);
    }

    #[test]
    fn tables() {
        let p = parse("table s of S in \"s.csv\"\n").unwrap();
        let t = p.tables().next().unwrap();
        let table = (t.name.as_str(), t.record.as_str(), t.path.as_str());
        assert_eq!(table, ("s", "S", "s.csv"));
    }

    #[test]
    fn parses_complete_example() {
        let p = parse(&expenses()).unwrap();
        assert_eq!(p.items.len(), 11);
        let r = p.records().next().unwrap();
        let fields: Vec<_> = r.fields().map(|f| f.name.as_str()).collect();
        assert_eq!(fields, ["name", "amount", "category"]);
        let t = p.tables().next().unwrap();
        let table = (t.name.as_str(), t.record.as_str(), t.path.as_str());
        assert_eq!(table, ("expenses", "Expense", "expenses.csv"));
        let ct = p.features().find(|f| f.name == "category_total").unwrap();
        let wanted = InputDecl {
            line: 11,
            name: "wanted".into(),
            ty: Type {
                item: ItemType::Plain(PlainType::Text),
                or_nothing: false,
            },
        };
        assert_eq!(ct.needs, vec![wanted]);
        assert_eq!(p.tests().count(), 4);
        let start = p.features().find(|f| f.name == "start").unwrap();
        assert_eq!(start.body.len(), 9);
        assert!(matches!(
            p.items[0],
            Item::Note {
                attached: false,
                ..
            }
        ));
    }

    #[test]
    fn list_input_types_and_record_notes() {
        let text = "record S\n  note the name\n  name as text\nfeature f\n  note why\n  needs xs as list of S, n as number\n  give n\n";
        let p = parse(text).unwrap();
        let f = p.features().next().unwrap();
        let list = ItemType::List(Box::new(ItemType::Record("S".into(), None)));
        assert_eq!(f.needs[0].ty, ty(list, false));
        assert_eq!(f.body.len(), 2);
    }

    fn ty(item: ItemType, or_nothing: bool) -> Type {
        Type { item, or_nothing }
    }

    fn list_of(item: ItemType) -> ItemType {
        ItemType::List(Box::new(item))
    }

    #[test]
    fn nested_types_parse() {
        let number = || ItemType::Plain(PlainType::Number);
        let cell = || ItemType::Record("Cell".into(), None);
        let text = "record Cell\n  next as Cell or nothing\n  lines as list of Line\nfeature f\n  needs grid as list of list of number\n  set e to empty list of list of number\n";
        let p = parse(text).unwrap();
        let fields: Vec<_> = p.records().next().unwrap().fields().collect();
        assert_eq!(fields[0].ty, ty(cell(), true));
        assert_eq!(
            fields[1].ty,
            ty(list_of(ItemType::Record("Line".into(), None)), false)
        );
        let f = p.features().next().unwrap();
        assert_eq!(f.needs[0].ty, ty(list_of(list_of(number())), false));
        let crate::ast::stmt::StmtKind::Set { value, .. } = &f.body[0].kind else {
            panic!("a set");
        };
        let crate::ast::ExprKind::EmptyList(item) = &value.kind else {
            panic!("an empty list");
        };
        assert_eq!(*item, list_of(number()));
    }

    #[test]
    fn or_nothing_covers_the_whole_type() {
        let p = parse("record Cell\n  next as list of Cell or nothing\n").unwrap();
        let f = p.records().next().unwrap().fields().next().unwrap();
        assert_eq!(
            f.ty,
            ty(list_of(ItemType::Record("Cell".into(), None)), true)
        );
    }

    #[test]
    fn a_bad_field_type_is_an_item_type_error() {
        let e = parse("record E\n  a as 5\n").unwrap_err().render();
        assert_eq!(
            e,
            "line 2: a as 5. Expected number, text, truth or a record name."
        );
    }

    #[test]
    fn or_in_a_type_must_be_followed_by_nothing() {
        let e = parse("record E\n  a as Cell or\n").unwrap_err().render();
        assert_eq!(
            e,
            "line 2: a as Cell or. or in a type must be followed by nothing."
        );
        let e = parse("record E\n  a as Cell or text\n")
            .unwrap_err()
            .render();
        assert_eq!(
            e,
            "line 2: a as Cell or text. or in a type must be followed by nothing."
        );
    }

    #[test]
    fn a_chain_of_list_of_is_refused_past_the_depth_limit() {
        // Deep enough to hit the limit; the stack is big so the test does not depend on frames.
        let run = || {
            let deep = format!("record E\n  a as {}number\n", "list of ".repeat(10_000));
            let e = parse(&deep).unwrap_err().problem;
            assert_eq!(e, "This expression is nested too deeply");
            let ok = format!("record E\n  a as {}number\n", "list of ".repeat(50));
            assert!(parse(&ok).is_ok());
        };
        let big = std::thread::Builder::new().stack_size(64 << 20);
        big.spawn(run).unwrap().join().unwrap();
    }

    #[test]
    fn top_level_errors() {
        let e = |t: &str| parse(t).unwrap_err().render();
        assert_eq!(
            e("show 1\n"),
            "line 1: show 1. Only record, table, feature, test and note can start a line at the top level."
        );
        assert_eq!(
            e("record expense\n  a as text\n"),
            "line 1: record expense. Record names start with a capital letter. Did you mean record Expense?"
        );
        assert_eq!(
            e("record E\n  a\n"),
            "line 2: a. a field needs as and a type after it."
        );
        assert_eq!(
            e("table t of E in data\n"),
            "line 1: table t of E in data. The file name is written in quotes. Did you mean table t of E in \"data\"?"
        );
        let missing = "line 1: table t of E in. table needs a file name in quotes, as in table t of E in \"t.csv\".";
        assert_eq!(e("table t of E in\n"), missing);
        assert_eq!(e("table t of E in"), missing);
        assert_eq!(
            e("table expenses of E in\n"),
            "line 1: table expenses of E in. table needs a file name in quotes, as in table expenses of E in \"expenses.csv\"."
        );
        assert_eq!(
            e("feature F\n  stop\n"),
            "line 1: feature F. Feature names start with a lowercase letter. Did you mean feature f?"
        );
        assert_eq!(
            e("feature f\n  add 1 total\n"),
            "line 2: add 1 total. add needs to, as in add 1 to total."
        );
        assert_eq!(
            e("feature f\n  show 1\n  needs a as number\n"),
            "line 3: needs a as number. needs must be the first line of a feature."
        );
        assert_eq!(
            e("feature f\n  needs a as number\n  needs b as text\n  stop\n"),
            "line 3: needs b as text. needs must be the first line of a feature."
        );
        assert_eq!(
            e("feature f\n  needs a as number\n"),
            "line 1: feature f. feature f needs at least one statement under it."
        );
        assert_eq!(
            e("test category total\n  stop\n"),
            "line 1: test category total. A test title is a sentence in quotes. Did you mean test \"category total\"?"
        );
        assert_eq!(
            e("record E\n  note x\n"),
            "line 1: record E. record E needs at least one field under it."
        );
        assert_eq!(
            e("record E\n  a as 5\n"),
            "line 2: a as 5. Expected number, text, truth or a record name."
        );
    }

    #[test]
    fn a_needs_input_without_as_names_the_input() {
        let e = |t: &str| parse(t).unwrap_err().render();
        assert_eq!(
            e("feature f\n  needs amount\n  show 1\n"),
            "line 2: needs amount. amount needs as and a type after it."
        );
        assert_eq!(
            e("feature f\n  needs a as number, b\n  show 1\n"),
            "line 2: needs a as number, b. b needs as and a type after it."
        );
        assert_eq!(
            e("feature f\n  needs amount number\n  show 1\n"),
            "line 2: needs amount number. amount needs as, as in needs amount as number."
        );
    }

    #[test]
    fn a_needs_input_with_as_but_no_type_is_reported_on_its_own_line() {
        let e = |t: &str| parse(t).unwrap_err().render();
        assert_eq!(
            e("feature f\n  needs n as\n  show 1\n"),
            "line 2: needs n as. n needs a type after as."
        );
        assert_eq!(
            e("feature f\n  needs a as number, b as\n  show 1\n"),
            "line 2: needs a as number, b as. b needs a type after as."
        );
    }

    #[test]
    fn bare_needs_and_untitled_test_have_their_own_messages() {
        let e = |t: &str| parse(t).unwrap_err().render();
        assert_eq!(
            e("feature f\n  needs\n  stop\n"),
            "line 2: needs. needs must name at least one input."
        );
        assert_eq!(
            e("test\n  stop\n"),
            "line 1: test. A test title is a sentence in quotes."
        );
    }

    #[test]
    fn first_line_cannot_be_indented() {
        let e = parse("  record E\n").unwrap_err().render();
        assert_eq!(
            e,
            "line 1: record E. The first line of a program cannot be indented."
        );
    }
}
