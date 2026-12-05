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
    pub program: Program,
}

/// A program's files: the main file first, then the others in load order.
pub struct Loaded {
    pub units: Vec<Unit>,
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
    index.insert(main_name.to_string(), 0);
    let mut next_id = 0;
    match build(main_text, next_id) {
        Ok((program, src, next)) => {
            next_id = next;
            units.push(Unit {
                path: None,
                src,
                program,
            });
        }
        Err(d) => {
            diags.push(d);
            units.push(placeholder(main_text));
        }
    }
    let mut k = 0;
    while k < units.len() {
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
            match build(&text, next_id) {
                Ok((program, src, next)) => {
                    next_id = next;
                    unit.program = program;
                    unit.src = src;
                }
                Err(d) => diags.push(in_file(d)),
            }
            units.push(unit);
        }
        k += 1;
    }
    diag::sort(&mut diags);
    let ok = !diags.iter().any(Diagnostic::is_error);
    (diags, ok.then_some(Loaded { units }))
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
}
