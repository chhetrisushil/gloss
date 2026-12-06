//! Loading a program: the main file, then every file it uses, each once, breadth first.

use std::collections::HashMap;

use super::folder::{Folder, FolderError};
use super::path;
use crate::ast::program::Program;
use crate::diag::{self, Diagnostic};
use crate::lexer;
use crate::parser;
use crate::source::Source;

/// One file of the program. `path` is `None` for the main file, else the `use` path as written.
pub struct Unit {
    pub path: Option<String>,
    pub src: Source,
    /// The file's text as read, before statements are joined: the flowcharts label a box with
    /// each line as written.
    pub written: Source,
    pub program: Program,
}

/// A program's files: the main file first, then the others in load order.
pub struct Loaded {
    /// The main file's name, as another file writes it after `of`.
    pub main_name: String,
    pub units: Vec<Unit>,
}

/// The file `of P` names when written in file `from` of `units`, whose main file is called
/// `main`, with no message: `None` when `P` is that file itself or `from` has no `use` of it.
pub fn unit_used(units: &[Unit], main: &str, from: usize, p: &str) -> Option<usize> {
    let own = units[from].path.as_deref().unwrap_or(main);
    if p == own || !units[from].program.uses.iter().any(|u| u.path == p) {
        return None;
    }
    let named = |u: &Unit| u.path.as_deref().unwrap_or(main) == p;
    units.iter().position(named)
}

const MAX_FILES: usize = 1000;
const MAX_LINES: usize = 1_048_575;

fn lines_of(text: &str) -> usize {
    text.split('\n').count() - usize::from(text.ends_with('\n'))
}

/// Lexes and parses one file the way `lib.rs::front_end` does, with ids starting at `first_id`.
fn build(text: &str, first_id: u32) -> Result<(Program, Source, u32), Diagnostic> {
    let src = Source::new(text);
    let toks = lexer::lex(&src)?;
    let src = src.with_statements(&lexer::statement_spans(&toks));
    let (program, next) = parser::parse_from(&toks, &src, first_id)?;
    Ok((program, src, next))
}

fn placeholder(text: &str) -> Unit {
    Unit {
        path: None,
        src: Source::new(text),
        written: Source::new(text),
        program: Program {
            uses: Vec::new(),
            leading: 0,
            items: Vec::new(),
        },
    }
}

fn folder_message(path: &str, error: FolderError) -> String {
    match error {
        FolderError::Missing => format!("\"{path}\" not found in the program's folder"),
        FolderError::Spelling(a) => format!(
            "\"{path}\" is spelled \"{a}\" in the program's folder; write it exactly as the file is named"
        ),
        FolderError::Leaves => {
            format!("\"{path}\" is a link to a file outside the program's folder")
        }
        FolderError::Unreadable(r) => format!("\"{path}\" cannot be read: {r}"),
    }
}

/// Loads the main file and the files it uses. Returns every message, and the program when there
/// was no error.
pub fn load(
    main_name: &str,
    main_text: &str,
    folder: &dyn Folder,
) -> (Vec<Diagnostic>, Option<Loaded>) {
    let mut diags = Vec::new();
    let mut units: Vec<Unit> = Vec::new();
    let mut index: HashMap<String, usize> = HashMap::new();
    // Each file is loaded once by its path as written (a file has one spelling). A link inside the
    // folder that reaches a loaded file under another path loads it again as a second unit; that
    // never reads outside the folder. The main file is the exception: a path that reaches it
    // under another name is refused (Folder::identity).
    index.insert(main_name.to_string(), 0);
    let main_id = folder.identity(main_name);
    let mut next_id = 0;
    match build(main_text, next_id) {
        Ok((program, src, next)) => {
            next_id = next;
            if !program.uses.is_empty() && lines_of(main_text) > MAX_LINES {
                diags.push(Diagnostic::program(too_long()));
            }
            units.push(Unit {
                path: None,
                src,
                written: Source::new(main_text),
                program,
            });
        }
        Err(d) => {
            diags.push(d);
            units.push(placeholder(main_text));
        }
    }
    let mut k = 0;
    'files: while k < units.len() {
        let tag = units[k].path.clone();
        let own = tag.clone().unwrap_or_else(|| main_name.to_string());
        let uses = units[k].program.uses.clone();
        let here = units[k].src.clone();
        let at = |d: Diagnostic| match &tag {
            Some(p) => d.in_file(k as u32, p),
            None => d,
        };
        let mut seen: HashMap<&str, u32> = HashMap::new();
        for decl in &uses {
            let error = |problem: String| at(Diagnostic::error(&here, decl.line, problem));
            if let Err(message) = path::check(&decl.path) {
                diags.push(error(message));
                continue;
            }
            if decl.path == own {
                diags.push(error("a file cannot use itself".to_string()));
                continue;
            }
            if let Some(first) = seen.get(decl.path.as_str()) {
                let message = format!("\"{}\" is already used on line {first}", decl.path);
                diags.push(error(message));
                continue;
            }
            seen.insert(&decl.path, decl.line);
            if index.contains_key(&decl.path) {
                continue;
            }
            // The main file reached by a link or another case is not a second file.
            let id = folder.identity(&decl.path);
            if id.is_some() && id == main_id {
                let message = format!(
                    "\"{}\" is the main file, which this program names \"{main_name}\"; write it that way",
                    decl.path
                );
                diags.push(error(message));
                continue;
            }
            if units.len() >= MAX_FILES {
                diags.push(error("this program has more than 1000 files".to_string()));
                break 'files;
            }
            let text = match folder.read(&decl.path) {
                Ok(text) => text,
                Err(e) => {
                    diags.push(error(folder_message(&decl.path, e)));
                    continue;
                }
            };
            let n = units.len();
            index.insert(decl.path.clone(), n);
            let in_file = |d: Diagnostic| d.in_file(n as u32, &decl.path);
            let mut unit = placeholder(&text);
            unit.path = Some(decl.path.clone());
            if lines_of(&text) > MAX_LINES {
                diags.push(in_file(Diagnostic::program(too_long())));
            } else {
                match build(&text, next_id) {
                    Ok((program, src, next)) => {
                        next_id = next;
                        unit.program = program;
                        unit.src = src;
                    }
                    Err(d) => diags.push(in_file(d)),
                }
            }
            units.push(unit);
        }
        k += 1;
    }
    diag::sort(&mut diags);
    let ok = !diags.iter().any(Diagnostic::is_error);
    (
        diags,
        ok.then_some(Loaded {
            main_name: main_name.to_string(),
            units,
        }),
    )
}

fn too_long() -> String {
    format!("this file has more than {MAX_LINES} lines, too many for a program in several files")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::program::folder::MemFolder;

    const FEATURE: &str = "feature f\n  give 1\n";

    fn with(uses: &[&str]) -> String {
        let lines: String = uses.iter().map(|u| format!("use \"{u}\"\n")).collect();
        format!("{lines}\n{FEATURE}")
    }

    fn messages(main: &str, files: &[(&str, &str)]) -> Vec<String> {
        let (diags, _) = load("main.gloss", main, &MemFolder::new(files));
        diags.iter().map(Diagnostic::render).collect()
    }

    fn paths(loaded: &Loaded) -> Vec<Option<&str>> {
        loaded.units.iter().map(|u| u.path.as_deref()).collect()
    }

    #[test]
    fn load_reads_every_file_once_in_use_order() {
        let folder = MemFolder::new(&[
            ("b.gloss", &with(&["a.gloss", "c.gloss"])),
            ("a.gloss", FEATURE),
            ("c.gloss", FEATURE),
        ]);
        let (diags, loaded) = load("main.gloss", &with(&["b.gloss", "a.gloss"]), &folder);
        assert!(diags.is_empty(), "{diags:?}");
        let loaded = loaded.unwrap();
        let order = [None, Some("b.gloss"), Some("a.gloss"), Some("c.gloss")];
        assert_eq!(paths(&loaded), order);
    }

    #[test]
    fn loader_keeps_each_files_written_text() {
        let used = "feature f\n  show 1,\n    2\n";
        let folder = MemFolder::new(&[("a.gloss", used)]);
        let main = "use \"a.gloss\"\nfeature start\n  show 1,\n    2\n";
        let (_, loaded) = load("main.gloss", main, &folder);
        let loaded = loaded.unwrap();
        for (unit, text) in loaded.units.iter().zip([main, used]) {
            let want: Vec<&str> = text.lines().collect();
            let got: Vec<&str> = (1..=want.len() as u32)
                .map(|i| unit.written.line(i))
                .collect();
            assert_eq!(got, want);
            assert!(unit.written.line_count() >= want.len() as u32);
        }
    }

    #[test]
    fn load_handles_cycles() {
        let folder = MemFolder::new(&[
            ("a.gloss", &with(&["b.gloss"])),
            ("b.gloss", &with(&["a.gloss", "main.gloss"])),
        ]);
        let (diags, loaded) = load("main.gloss", &with(&["a.gloss"]), &folder);
        assert!(diags.is_empty(), "{diags:?}");
        let loaded = loaded.unwrap();
        assert_eq!(paths(&loaded), [None, Some("a.gloss"), Some("b.gloss")]);
    }

    #[test]
    fn a_file_that_uses_the_main_file_loads_nothing_new() {
        let folder = MemFolder::new(&[("a.gloss", &with(&["main.gloss"]))]);
        let (diags, loaded) = load("main.gloss", &with(&["a.gloss"]), &folder);
        assert!(diags.is_empty(), "{diags:?}");
        assert_eq!(paths(&loaded.unwrap()), [None, Some("a.gloss")]);
    }

    /// A folder in which `real.gloss` and `link.gloss` are the same file.
    struct Aliased(MemFolder);

    impl Folder for Aliased {
        fn read(&self, path: &str) -> Result<String, FolderError> {
            self.0.read(path)
        }
        fn identity(&self, path: &str) -> Option<std::path::PathBuf> {
            let same = ["real.gloss", "link.gloss"].contains(&path);
            Some(if same { "real.gloss" } else { path }.into())
        }
    }

    #[test]
    fn a_used_file_that_is_the_main_file_under_another_name_is_refused() {
        let folder = Aliased(MemFolder::new(&[
            ("a.gloss", &with(&["real.gloss"])),
            ("real.gloss", FEATURE),
        ]));
        let (diags, loaded) = load("link.gloss", &with(&["a.gloss"]), &folder);
        let shown: Vec<String> = diags.iter().map(Diagnostic::render).collect();
        let want = "a.gloss line 1: use \"real.gloss\". \"real.gloss\" is the main file, which this program names \"link.gloss\"; write it that way.";
        assert_eq!(shown, [want]);
        assert!(loaded.is_none());
    }

    #[test]
    fn expression_ids_are_unique_across_files() {
        let folder = MemFolder::new(&[("a.gloss", FEATURE), ("b.gloss", FEATURE)]);
        let (_, loaded) = load("main.gloss", &with(&["a.gloss", "b.gloss"]), &folder);
        let mut ids = Vec::new();
        for unit in loaded.unwrap().units {
            let text = format!("{:?}", unit.program);
            ids.extend(text.match_indices("ExprId(").map(|(i, _)| {
                let rest = &text[i + 7..];
                rest[..rest.find(')').unwrap()].parse::<u32>().unwrap()
            }));
        }
        assert_eq!(ids.len(), 3);
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), 3);
    }

    #[test]
    fn load_messages() {
        let ok = [("a.gloss", FEATURE)];
        let main = |u: &str| format!("{u}\n{FEATURE}");
        let cases = [
            (
                main("use \"../a.gloss\""),
                "line 1: use \"../a.gloss\". \"../a.gloss\" leaves the program's folder; a use names a file in the program's folder or below it.",
            ),
            (
                main("use \"a.txt\""),
                "line 1: use \"a.txt\". \"a.txt\" is not a program file; a use names parts of letters, digits, _ and - joined by /, ending in .gloss.",
            ),
            (
                main("use \"main.gloss\""),
                "line 1: use \"main.gloss\". a file cannot use itself.",
            ),
            (
                main("use \"a.gloss\"\nuse \"a.gloss\""),
                "line 2: use \"a.gloss\". \"a.gloss\" is already used on line 1.",
            ),
            (
                main("use \"none.gloss\""),
                "line 1: use \"none.gloss\". \"none.gloss\" not found in the program's folder.",
            ),
            (
                main("use \"A.gloss\""),
                "line 1: use \"A.gloss\". \"A.gloss\" is spelled \"a.gloss\" in the program's folder; write it exactly as the file is named.",
            ),
        ];
        for (text, expected) in cases {
            assert_eq!(messages(&text, &ok), [expected]);
        }
        let own = [("a.gloss", "use \"a.gloss\"\n\nfeature f\n  give 1\n")];
        assert_eq!(
            messages(&with(&["a.gloss"]), &own),
            ["a.gloss line 1: use \"a.gloss\". a file cannot use itself."]
        );
        let missing = [("a.gloss", "use \"x/b.gloss\"\n\nfeature f\n  give 1\n")];
        assert_eq!(
            messages(&with(&["a.gloss"]), &missing),
            ["a.gloss line 1: use \"x/b.gloss\". \"x/b.gloss\" not found in the program's folder."]
        );
    }

    #[test]
    fn the_thousand_and_first_file_is_refused() {
        let names: Vec<String> = (0..1000).map(|i| format!("f{i}.gloss")).collect();
        let files: Vec<(&str, &str)> = names.iter().map(|n| (n.as_str(), FEATURE)).collect();
        let refs: Vec<&str> = names.iter().map(String::as_str).collect();
        // main plus 999 files is 1000 files: allowed.
        let (diags, loaded) = load("main.gloss", &with(&refs[..999]), &MemFolder::new(&files));
        assert!(diags.is_empty(), "{diags:?}");
        assert_eq!(loaded.unwrap().units.len(), 1000);
        let (diags, loaded) = load("main.gloss", &with(&refs), &MemFolder::new(&files));
        let shown: Vec<String> = diags.iter().map(Diagnostic::render).collect();
        let want = "line 1000: use \"f999.gloss\". this program has more than 1000 files.";
        assert_eq!(shown, [want]);
        assert!(loaded.is_none());
    }

    #[test]
    fn the_line_limit_is_exact() {
        let at = "\n".repeat(MAX_LINES);
        let over = "\n".repeat(MAX_LINES + 1);
        // A single-file program's main file is not limited.
        assert!(load("main.gloss", &over, &MemFolder::new(&[])).0.is_empty());
        let uses = with(&["a.gloss"]);
        assert!(messages(&uses, &[("a.gloss", &at)]).is_empty());
        let want = "a.gloss: this file has more than 1048575 lines, too many for a program in several files.";
        assert_eq!(messages(&uses, &[("a.gloss", &over)]), [want]);
        let main = |blank: usize| format!("use \"a.gloss\"\n{}", "\n".repeat(blank));
        assert!(messages(&main(MAX_LINES - 1), &[("a.gloss", FEATURE)]).is_empty());
        let want =
            "this file has more than 1048575 lines, too many for a program in several files.";
        assert_eq!(messages(&main(MAX_LINES), &[("a.gloss", FEATURE)]), [want]);
    }

    struct Stub;

    impl Folder for Stub {
        fn read(&self, path: &str) -> Result<String, FolderError> {
            match path {
                "link.gloss" => Err(FolderError::Leaves),
                "bad.gloss" => Err(FolderError::Unreadable("it is not text".to_string())),
                _ => Ok(with(&["link.gloss", "bad.gloss"])),
            }
        }
    }

    #[test]
    fn leaves_and_unreadable_messages_render() {
        let leaves =
            "use \"link.gloss\". \"link.gloss\" is a link to a file outside the program's folder.";
        let bad = "use \"bad.gloss\". \"bad.gloss\" cannot be read: it is not text.";
        let render = |text: &str| -> Vec<String> {
            load("main.gloss", text, &Stub)
                .0
                .iter()
                .map(Diagnostic::render)
                .collect()
        };
        assert_eq!(
            render(&with(&["link.gloss", "bad.gloss"])),
            [format!("line 1: {leaves}"), format!("line 2: {bad}")]
        );
        assert_eq!(
            render(&with(&["a.gloss"])),
            [
                format!("a.gloss line 1: {leaves}"),
                format!("a.gloss line 2: {bad}")
            ]
        );
    }

    #[test]
    fn a_parse_error_in_one_file_does_not_hide_another() {
        let bad = "feature\n";
        let folder = [("a.gloss", bad), ("b.gloss", bad), ("c.gloss", FEATURE)];
        let shown = messages(&with(&["a.gloss", "b.gloss", "c.gloss"]), &folder);
        assert_eq!(shown.len(), 2, "{shown:?}");
        assert!(shown[0].starts_with("a.gloss line 1: "), "{shown:?}");
        assert!(shown[1].starts_with("b.gloss line 1: "), "{shown:?}");
        let (_, loaded) = load("main.gloss", &with(&["a.gloss"]), &MemFolder::new(&folder));
        assert!(loaded.is_none());
    }

    #[test]
    fn a_main_file_error_has_no_file_prefix() {
        let shown = messages("feature\n", &[]);
        assert_eq!(shown.len(), 1);
        assert!(shown[0].starts_with("line 1: "), "{shown:?}");
    }

    #[test]
    fn an_invalid_path_is_not_read() {
        // "A.gloss/../x" would be a Spelling or Missing if read; the path rule answers first.
        let shown = messages(&with(&["a/../x.gloss"]), &[]);
        assert_eq!(shown.len(), 1);
        assert!(
            shown[0].contains("leaves the program's folder"),
            "{shown:?}"
        );
    }
}
