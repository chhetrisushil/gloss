//! Where the files of a program come from: a folder on disk, or one in memory for tests.

use std::collections::BTreeMap;
use std::io::Read;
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

    /// A name for the file `path` reaches that is the same for every path reaching it (a link,
    /// another spelling of the case), or `None` when the folder cannot tell.
    fn identity(&self, _path: &str) -> Option<PathBuf> {
        None
    }
}

/// The most a program file may hold, in bytes.
const MAX_BYTES: u64 = 64 << 20;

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

impl StdFolder {
    /// The canonical path `path` reaches inside the folder, and its spelling on disk when that
    /// differs from `path`; every part is checked as `read` requires.
    fn locate(&self, path: &str) -> Result<(PathBuf, Option<String>), FolderError> {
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
                if name.eq_ignore_ascii_case(part) && folded.as_ref().is_none_or(|f| name < *f) {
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
        Ok((here, spelled.then(|| actual.join("/"))))
    }
}

impl Folder for StdFolder {
    fn read(&self, path: &str) -> Result<String, FolderError> {
        let (here, spelling) = self.locate(path)?;
        if let Some(spelling) = spelling {
            return Err(FolderError::Spelling(spelling));
        }
        // Read through the canonical path just checked, and only a regular file that is not a
        // link. The handle is then checked against that path's own entry, so a file swapped
        // for a link or another file after the check is refused; a swap after that needs write
        // access to the program folder during the build and is a residual race.
        let not_regular = || FolderError::Unreadable("not a regular file".to_string());
        let entry = std::fs::symlink_metadata(&here).map_err(unreadable)?;
        if !entry.file_type().is_file() {
            return Err(not_regular());
        }
        let file = std::fs::File::open(&here).map_err(unreadable)?;
        let meta = file.metadata().map_err(unreadable)?;
        if !meta.is_file() {
            return Err(not_regular());
        }
        if !same_entry(&meta, &entry) {
            let changed = "it changed while it was being read";
            return Err(FolderError::Unreadable(changed.to_string()));
        }
        let mut bytes = Vec::new();
        file.take(MAX_BYTES + 1)
            .read_to_end(&mut bytes)
            .map_err(unreadable)?;
        if bytes.len() as u64 > MAX_BYTES {
            return Err(FolderError::Unreadable(
                "it is larger than 64 MiB".to_string(),
            ));
        }
        String::from_utf8(bytes).map_err(|_| FolderError::Unreadable("it is not text".to_string()))
    }

    fn identity(&self, path: &str) -> Option<PathBuf> {
        self.locate(path).ok().map(|(here, _)| here)
    }
}

/// Whether an open file's metadata and a path's entry are the same file: the same size and
/// modification time everywhere, and on unix also the same device and inode.
fn same_entry(open: &std::fs::Metadata, entry: &std::fs::Metadata) -> bool {
    let portable = open.len() == entry.len() && open.modified().ok() == entry.modified().ok();
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        portable && (open.dev(), open.ino()) == (entry.dev(), entry.ino())
    }
    #[cfg(not(unix))]
    {
        portable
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
        match self.files.keys().find(|k| k.eq_ignore_ascii_case(path)) {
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

    /// A fresh folder under the system temp folder, removed when dropped (also on a failed test).
    struct Temp(PathBuf);

    impl std::ops::Deref for Temp {
        type Target = Path;
        fn deref(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn temp_dir() -> Temp {
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!("gloss-folder-{}-{n}", std::process::id()));
        if dir.exists() {
            std::fs::remove_dir_all(&dir).unwrap();
        }
        std::fs::create_dir_all(&dir).unwrap();
        Temp(dir)
    }

    #[test]
    fn std_folder_reads_a_nested_file() {
        let dir = temp_dir();
        std::fs::create_dir_all(dir.join("a/b")).unwrap();
        std::fs::write(dir.join("a/b/c.gloss"), "hello\n").unwrap();
        let folder = StdFolder::new(&dir);
        assert_eq!(folder.read("a/b/c.gloss"), Ok("hello\n".to_string()));
    }

    #[test]
    fn std_folder_reports_a_missing_file() {
        let dir = temp_dir();
        std::fs::create_dir_all(dir.join("a")).unwrap();
        let folder = StdFolder::new(&dir);
        assert_eq!(folder.read("none.gloss"), Err(FolderError::Missing));
        assert_eq!(folder.read("a/none.gloss"), Err(FolderError::Missing));
        assert_eq!(folder.read("zz/none.gloss"), Err(FolderError::Missing));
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
    }

    #[test]
    fn same_entry_tells_one_file_from_another() {
        let dir = temp_dir();
        std::fs::write(dir.join("a.gloss"), "a\n").unwrap();
        std::fs::write(dir.join("b.gloss"), "bb\n").unwrap();
        let a = std::fs::symlink_metadata(dir.join("a.gloss")).unwrap();
        let open = std::fs::File::open(dir.join("a.gloss")).unwrap();
        let b = std::fs::symlink_metadata(dir.join("b.gloss")).unwrap();
        assert!(same_entry(&open.metadata().unwrap(), &a));
        assert!(!same_entry(&b, &a));
    }

    #[cfg(unix)]
    #[test]
    fn std_folder_refuses_a_link_that_leaves() {
        let dir = temp_dir();
        let other = temp_dir();
        std::fs::write(other.join("secret.gloss"), "s\n").unwrap();
        std::os::unix::fs::symlink(other.join("secret.gloss"), dir.join("link.gloss")).unwrap();
        std::os::unix::fs::symlink(&*other, dir.join("sub")).unwrap();
        let folder = StdFolder::new(&dir);
        assert_eq!(folder.read("link.gloss"), Err(FolderError::Leaves));
        assert_eq!(folder.read("sub/secret.gloss"), Err(FolderError::Leaves));
    }

    #[cfg(unix)]
    #[test]
    fn std_folder_follows_a_link_that_stays() {
        let dir = temp_dir();
        std::fs::write(dir.join("real.gloss"), "r\n").unwrap();
        std::os::unix::fs::symlink(dir.join("real.gloss"), dir.join("link.gloss")).unwrap();
        let folder = StdFolder::new(&dir);
        assert_eq!(folder.read("link.gloss"), Ok("r\n".to_string()));
    }

    #[test]
    fn std_folder_reports_bytes_that_are_not_text() {
        let dir = temp_dir();
        std::fs::write(dir.join("bad.gloss"), [0xff, 0xfe, 0x00]).unwrap();
        std::fs::create_dir_all(dir.join("x.gloss")).unwrap();
        let folder = StdFolder::new(&dir);
        assert!(matches!(
            folder.read("bad.gloss"),
            Err(FolderError::Unreadable(r)) if r == "it is not text"
        ));
        assert!(matches!(
            folder.read("x.gloss"),
            Err(FolderError::Unreadable(r)) if r == "not a regular file"
        ));
    }

    #[cfg(unix)]
    #[test]
    fn std_folder_handles_links_in_the_root_and_relative_links() {
        let dir = temp_dir();
        let other = temp_dir();
        std::fs::create_dir_all(dir.join("real")).unwrap();
        std::fs::write(dir.join("real/x.gloss"), "x\n").unwrap();
        // A directory link that stays inside.
        std::os::unix::fs::symlink("real", dir.join("sub")).unwrap();
        // A relative link whose `..` leaves the folder.
        std::fs::write(other.join("secret.gloss"), "s\n").unwrap();
        let name = other.file_name().unwrap().to_str().unwrap().to_string();
        std::os::unix::fs::symlink(format!("../{name}/secret.gloss"), dir.join("out.gloss"))
            .unwrap();
        let folder = StdFolder::new(&dir);
        assert_eq!(folder.read("sub/x.gloss"), Ok("x\n".to_string()));
        assert_eq!(folder.read("out.gloss"), Err(FolderError::Leaves));
        // A root that is itself a link.
        let root_link = other.join("root-link");
        std::os::unix::fs::symlink(&*dir, &root_link).unwrap();
        let folder = StdFolder::new(&root_link);
        assert_eq!(folder.read("real/x.gloss"), Ok("x\n".to_string()));
    }

    #[cfg(unix)]
    #[test]
    fn std_folder_gives_one_identity_to_a_file_reached_by_a_link_or_another_case() {
        let dir = temp_dir();
        std::fs::write(dir.join("real.gloss"), "r\n").unwrap();
        std::fs::write(dir.join("other.gloss"), "o\n").unwrap();
        std::os::unix::fs::symlink("real.gloss", dir.join("link.gloss")).unwrap();
        let folder = StdFolder::new(&dir);
        let real = folder.identity("real.gloss");
        assert!(real.is_some());
        assert_eq!(folder.identity("link.gloss"), real);
        assert_eq!(folder.identity("REAL.gloss"), real);
        assert_ne!(folder.identity("other.gloss"), real);
        assert_eq!(folder.identity("none.gloss"), None);
    }

    #[test]
    fn std_folder_refuses_a_file_over_the_size_limit() {
        let dir = temp_dir();
        let file = std::fs::File::create(dir.join("big.gloss")).unwrap();
        file.set_len(MAX_BYTES + 1).unwrap();
        let folder = StdFolder::new(&dir);
        assert_eq!(
            folder.read("big.gloss"),
            Err(FolderError::Unreadable(
                "it is larger than 64 MiB".to_string()
            ))
        );
    }

    #[test]
    fn std_folder_with_an_empty_root_means_the_current_folder() {
        let folder = StdFolder::new(Path::new(""));
        assert_eq!(folder.read("nothing-here.gloss"), Err(FolderError::Missing));
        // Tests run in the package folder, so `.` is found only if it really was used.
        assert!(folder.read("Cargo.toml").unwrap().contains("[package]"));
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
