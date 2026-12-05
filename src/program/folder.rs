//! Where the files of a program come from: a folder on disk, or one in memory for tests.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Why a file of the program could not be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FolderError {
    /// No file has that name.
    Missing,
    /// A file has that name only when letters are compared without their case; this is its path.
    Spelling(String),
    /// A link on the way leads outside the folder.
    Leaves,
    /// The file is there but cannot be read as text; the reason.
    Unreadable(String),
}

/// A folder of program files; a path is parts joined by `/`, already checked by `path::check`.
pub trait Folder {
    fn read(&self, path: &str) -> Result<String, FolderError>;
}

/// The folder on disk that holds the main file.
pub struct StdFolder {
    root: PathBuf,
}

impl StdFolder {
    /// An empty `root` means the current folder.
    pub fn new(root: &Path) -> StdFolder {
        let root = if root.as_os_str().is_empty() {
            PathBuf::from(".")
        } else {
            root.to_path_buf()
        };
        StdFolder { root }
    }
}

fn unreadable(e: impl std::fmt::Display) -> FolderError {
    FolderError::Unreadable(e.to_string())
}

impl Folder for StdFolder {
    fn read(&self, path: &str) -> Result<String, FolderError> {
        let root = std::fs::canonicalize(&self.root).map_err(unreadable)?;
        let mut here = root.clone();
        let mut actual: Vec<String> = Vec::new();
        let mut spelled = false;
        for part in path.split('/') {
            let mut exact = false;
            let mut folded: Option<String> = None;
            let entries = std::fs::read_dir(&here).map_err(|e| match e.kind() {
                std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory => {
                    FolderError::Missing
                }
                _ => unreadable(e),
            })?;
            for entry in entries {
                let entry = entry.map_err(unreadable)?;
                let Some(name) = entry.file_name().to_str().map(str::to_string) else {
                    continue;
                };
                if name == part {
                    exact = true;
                    break;
                }
                if name.to_lowercase() == part.to_lowercase()
                    && folded.as_ref().is_none_or(|f| name < *f)
                {
                    folded = Some(name);
                }
            }
            let name = if exact {
                part.to_string()
            } else if let Some(name) = folded {
                spelled = true;
                name
            } else {
                return Err(FolderError::Missing);
            };
            here.push(&name);
            actual.push(name);
            let is_link = std::fs::symlink_metadata(&here)
                .map_err(unreadable)?
                .file_type()
                .is_symlink();
            if is_link {
                here = std::fs::canonicalize(&here).map_err(|_| FolderError::Missing)?;
                if !here.starts_with(&root) {
                    return Err(FolderError::Leaves);
                }
            }
        }
        if spelled {
            return Err(FolderError::Spelling(actual.join("/")));
        }
        // Read through the path just checked, so a link swapped since cannot redirect the read.
        let bytes = std::fs::read(&here).map_err(unreadable)?;
        String::from_utf8(bytes)
            .map_err(|_| FolderError::Unreadable("it is not text (not valid UTF-8)".to_string()))
    }
}

/// A folder held in memory, for tests.
#[doc(hidden)]
pub struct MemFolder {
    files: BTreeMap<String, String>,
}

impl MemFolder {
    pub fn new(files: &[(&str, &str)]) -> MemFolder {
        MemFolder {
            files: files
                .iter()
                .map(|(p, t)| (p.to_string(), t.to_string()))
                .collect(),
        }
    }
}

impl Folder for MemFolder {
    fn read(&self, path: &str) -> Result<String, FolderError> {
        if let Some(text) = self.files.get(path) {
            return Ok(text.clone());
        }
        let lower = path.to_lowercase();
        match self.files.keys().find(|k| k.to_lowercase() == lower) {
            Some(actual) => Err(FolderError::Spelling(actual.clone())),
            None => Err(FolderError::Missing),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    static COUNTER: AtomicU32 = AtomicU32::new(0);

    fn temp_dir() -> PathBuf {
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!("gloss-folder-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn std_folder_reads_a_nested_file() {
        let dir = temp_dir();
        std::fs::create_dir_all(dir.join("a/b")).unwrap();
        std::fs::write(dir.join("a/b/c.gloss"), "hello\n").unwrap();
        let folder = StdFolder::new(&dir);
        assert_eq!(folder.read("a/b/c.gloss"), Ok("hello\n".to_string()));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn std_folder_reports_a_missing_file() {
        let dir = temp_dir();
        std::fs::create_dir_all(dir.join("a")).unwrap();
        let folder = StdFolder::new(&dir);
        assert_eq!(folder.read("none.gloss"), Err(FolderError::Missing));
        assert_eq!(folder.read("a/none.gloss"), Err(FolderError::Missing));
        assert_eq!(folder.read("zz/none.gloss"), Err(FolderError::Missing));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn std_folder_reports_a_case_only_difference() {
        let dir = temp_dir();
        std::fs::create_dir_all(dir.join("Sub")).unwrap();
        std::fs::write(dir.join("Reports.gloss"), "x\n").unwrap();
        std::fs::write(dir.join("Sub/Deep.gloss"), "x\n").unwrap();
        let folder = StdFolder::new(&dir);
        assert_eq!(
            folder.read("reports.gloss"),
            Err(FolderError::Spelling("Reports.gloss".to_string()))
        );
        assert_eq!(
            folder.read("sub/deep.gloss"),
            Err(FolderError::Spelling("Sub/Deep.gloss".to_string()))
        );
        assert_eq!(folder.read("Reports.gloss"), Ok("x\n".to_string()));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn std_folder_refuses_a_link_that_leaves() {
        let dir = temp_dir();
        let other = temp_dir();
        std::fs::write(other.join("secret.gloss"), "s\n").unwrap();
        std::os::unix::fs::symlink(other.join("secret.gloss"), dir.join("link.gloss")).unwrap();
        std::os::unix::fs::symlink(&other, dir.join("sub")).unwrap();
        let folder = StdFolder::new(&dir);
        assert_eq!(folder.read("link.gloss"), Err(FolderError::Leaves));
        assert_eq!(folder.read("sub/secret.gloss"), Err(FolderError::Leaves));
        std::fs::remove_dir_all(&dir).unwrap();
        std::fs::remove_dir_all(&other).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn std_folder_follows_a_link_that_stays() {
        let dir = temp_dir();
        std::fs::write(dir.join("real.gloss"), "r\n").unwrap();
        std::os::unix::fs::symlink(dir.join("real.gloss"), dir.join("link.gloss")).unwrap();
        let folder = StdFolder::new(&dir);
        assert_eq!(folder.read("link.gloss"), Ok("r\n".to_string()));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn std_folder_reports_bytes_that_are_not_text() {
        let dir = temp_dir();
        std::fs::write(dir.join("bad.gloss"), [0xff, 0xfe, 0x00]).unwrap();
        std::fs::create_dir_all(dir.join("d.gloss")).unwrap();
        let folder = StdFolder::new(&dir);
        assert!(matches!(
            folder.read("bad.gloss"),
            Err(FolderError::Unreadable(_))
        ));
        assert!(matches!(
            folder.read("d.gloss"),
            Err(FolderError::Unreadable(_))
        ));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn std_folder_with_an_empty_root_means_the_current_folder() {
        let folder = StdFolder::new(Path::new(""));
        assert_eq!(folder.read("nothing-here.gloss"), Err(FolderError::Missing));
    }

    #[test]
    fn mem_folder_matches_exactly_then_ignoring_case() {
        let folder = MemFolder::new(&[("a/B.gloss", "x")]);
        assert_eq!(folder.read("a/B.gloss"), Ok("x".to_string()));
        assert_eq!(
            folder.read("A/b.gloss"),
            Err(FolderError::Spelling("a/B.gloss".to_string()))
        );
        assert_eq!(folder.read("c.gloss"), Err(FolderError::Missing));
    }
}
