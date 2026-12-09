//! Where the file tools may write (D20): only under the resolved working directory, and
//! never under a `.git` directory. This guards against a model's mistakes; it is not a
//! sandbox (the shell writes anywhere) and does not limit reads.
//!
//! rig resolves paths itself, the same way on both targets, instead of calling
//! `fs::canonicalize`: that needs `realpath` from waos's libc, and fails for a file that
//! does not exist yet. Only `symlink_metadata` and `read_link` are used.

use std::collections::VecDeque;
use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

/// The most symlinks followed while resolving one path; more is an error, so every
/// resolution ends, symlink loops included.
pub const MAX_LINKS: usize = 40;

/// The resolved working directory, the only tree the file tools write to.
#[derive(Debug, Clone, PartialEq)]
pub struct Root {
    real: PathBuf,
}

/// A path the file tools may write.
#[derive(Debug, Clone, PartialEq)]
pub struct Target {
    /// Where the bytes go: every existing component resolved.
    pub real: PathBuf,
    /// The path relative to the root, for messages and prompts.
    pub shown: String,
    /// Whether the file exists now.
    pub exists: bool,
}

/// The outcome of resolving a path: the path and whether all of it exists.
struct Resolved {
    path: PathBuf,
    exists: bool,
}

impl Root {
    /// The root for working directory `cwd`, resolved itself (`/tmp` → `/private/tmp`).
    /// `cwd` must be absolute and exist.
    pub fn new(cwd: &Path) -> io::Result<Root> {
        if !cwd.is_absolute() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("{} is not an absolute path", cwd.display()),
            ));
        }
        let resolved = resolve(Path::new("/"), cwd).map_err(io::Error::other)?;
        if !resolved.exists {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                format!("{} does not exist", cwd.display()),
            ));
        }
        Ok(Root {
            real: resolved.path,
        })
    }

    /// The resolved working directory, for messages and tool descriptions.
    pub fn display(&self) -> &Path {
        &self.real
    }

    /// Turns `path` from the model into the file rig would write, or a refusal text
    /// starting `error:` (the Design's "Resolving a path").
    pub fn resolve_for_write(&self, path: &str) -> Result<Target, String> {
        let resolved = resolve(&self.real, Path::new(path)).map_err(|e| format!("error: {e}"))?;
        let below = match resolved.path.strip_prefix(&self.real) {
            Ok(below) => below,
            Err(_) => {
                return Err(format!(
                    "error: {path} is outside the working directory {}",
                    self.real.display()
                ));
            }
        };
        if below.components().any(|c| {
            c.as_os_str()
                .to_str()
                .is_some_and(|s| s.eq_ignore_ascii_case(".git"))
        }) {
            return Err(format!(
                "error: {path} is under .git, which rig does not write to"
            ));
        }
        if resolved.exists && fs::symlink_metadata(&resolved.path).is_ok_and(|m| m.is_dir()) {
            return Err(format!("error: {path} is a directory"));
        }
        Ok(Target {
            shown: below.to_string_lossy().into_owned(),
            real: resolved.path,
            exists: resolved.exists,
        })
    }
}

/// Resolves `path` against `base` (used when `path` is relative; must be resolved and
/// absolute itself): `.` skipped, `..` popped, symlinks followed for as long as the
/// components exist, at most `MAX_LINKS` of them.
fn resolve(base: &Path, path: &Path) -> Result<Resolved, String> {
    let mut out = if path.is_absolute() {
        PathBuf::from("/")
    } else {
        base.to_path_buf()
    };
    // The components still to walk. A symlink's target is put in front of the rest, so
    // links inside a link's target are followed too.
    let mut todo: VecDeque<OsString> = VecDeque::new();
    push_front(&mut todo, path);
    let mut exists = true;
    let mut links = 0;
    while let Some(name) = todo.pop_front() {
        if name == "." {
            continue;
        }
        if name == ".." {
            out.pop();
            continue;
        }
        out.push(&name);
        if !exists {
            continue;
        }
        match fs::symlink_metadata(&out) {
            Ok(meta) if meta.file_type().is_symlink() => {
                links += 1;
                if links > MAX_LINKS {
                    return Err(format!(
                        "{} has more than {MAX_LINKS} symlinks to follow (a loop?)",
                        path.display()
                    ));
                }
                let target = fs::read_link(&out)
                    .map_err(|e| format!("cannot read the link {}: {e}", out.display()))?;
                out.pop();
                if target.is_absolute() {
                    out = PathBuf::from("/");
                }
                push_front(&mut todo, &target);
            }
            Ok(_) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => exists = false,
            Err(e) => return Err(format!("cannot look up {}: {e}", out.display())),
        }
    }
    Ok(Resolved { path: out, exists })
}

/// Puts the components of `path` (without its root) in front of `todo`, in order.
fn push_front(todo: &mut VecDeque<OsString>, path: &Path) {
    for c in path.components().rev() {
        match c {
            Component::RootDir | Component::Prefix(_) => {}
            Component::CurDir => todo.push_front(".".into()),
            Component::ParentDir => todo.push_front("..".into()),
            Component::Normal(name) => todo.push_front(name.to_owned()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    /// A fresh directory under the system temp dir, removed when dropped. Its path is the
    /// one `temp_dir` gives, which may itself pass through a symlink (`/tmp` on macOS).
    struct TempDir(PathBuf);

    impl TempDir {
        fn new(name: &str) -> TempDir {
            let dir = std::env::temp_dir().join(format!("rig-paths-{}-{name}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            TempDir(dir)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// A temp dir with `work/` as the root, holding `src/main.rs`, `README.md` and
    /// `docs/`, and a sibling `y/` outside it.
    fn project(name: &str) -> (TempDir, Root) {
        let tmp = TempDir::new(name);
        let work = tmp.0.join("work");
        fs::create_dir_all(work.join("src")).unwrap();
        fs::create_dir_all(work.join("docs")).unwrap();
        fs::create_dir_all(tmp.0.join("y")).unwrap();
        fs::write(work.join("src/main.rs"), "fn main() {}\n").unwrap();
        fs::write(work.join("README.md"), "# x\n").unwrap();
        let root = Root::new(&work).unwrap();
        (tmp, root)
    }

    fn refused(root: &Root, path: &str) -> String {
        root.resolve_for_write(path).expect_err(path)
    }

    #[test]
    fn a_relative_file_inside_is_allowed() {
        let (_tmp, root) = project("relative");
        let t = root.resolve_for_write("src/main.rs").unwrap();
        assert_eq!(t.real, root.display().join("src/main.rs"));
        assert_eq!(t.shown, "src/main.rs");
        assert!(t.exists);
    }

    #[test]
    fn an_absolute_path_inside_is_allowed() {
        let (tmp, root) = project("absolute");
        // Given unresolved, through the temp dir's own path.
        let abs = tmp.0.join("work/src/main.rs");
        let t = root.resolve_for_write(abs.to_str().unwrap()).unwrap();
        assert_eq!(t.real, root.display().join("src/main.rs"));
        assert_eq!(t.shown, "src/main.rs");
    }

    #[test]
    fn dot_dot_that_stays_inside_is_allowed() {
        let (_tmp, root) = project("dotdot-in");
        let t = root.resolve_for_write("src/../README.md").unwrap();
        assert_eq!(t.real, root.display().join("README.md"));
        assert_eq!(t.shown, "README.md");
        assert!(t.exists);
    }

    #[test]
    fn dot_dot_that_leaves_is_refused() {
        let (_tmp, root) = project("dotdot-out");
        let e = refused(&root, "../y/file");
        assert_eq!(
            e,
            format!(
                "error: ../y/file is outside the working directory {}",
                root.display().display()
            )
        );
    }

    #[test]
    fn a_new_file_in_missing_directories_is_allowed() {
        let (_tmp, root) = project("new");
        let t = root.resolve_for_write("docs/new/deep/note.md").unwrap();
        assert_eq!(t.real, root.display().join("docs/new/deep/note.md"));
        assert_eq!(t.shown, "docs/new/deep/note.md");
        assert!(!t.exists);
    }

    #[test]
    fn dot_dot_after_a_missing_directory_still_pops() {
        let (_tmp, root) = project("new-dotdot");
        let t = root.resolve_for_write("docs/new/../../../y/f").unwrap_err();
        assert!(t.contains("outside the working directory"), "{t}");
    }

    #[test]
    fn a_symlink_to_a_directory_outside_is_refused() {
        let (tmp, root) = project("link-out");
        symlink(tmp.0.join("y"), root.display().join("out")).unwrap();
        let e = refused(&root, "out/file");
        assert!(
            e.starts_with("error: out/file is outside the working directory"),
            "{e}"
        );
    }

    #[test]
    fn a_symlink_to_a_directory_inside_is_resolved() {
        let (_tmp, root) = project("link-in");
        symlink("src", root.display().join("code")).unwrap();
        let t = root.resolve_for_write("code/main.rs").unwrap();
        assert_eq!(t.real, root.display().join("src/main.rs"));
        assert_eq!(t.shown, "src/main.rs");
        assert!(t.exists);
    }

    #[test]
    fn a_symlinked_file_resolves_to_its_target() {
        let (_tmp, root) = project("link-file");
        symlink("../README.md", root.display().join("docs/readme")).unwrap();
        let t = root.resolve_for_write("docs/readme").unwrap();
        assert_eq!(t.real, root.display().join("README.md"));
        assert_eq!(t.shown, "README.md");
        assert!(t.exists);
    }

    #[test]
    fn a_dangling_symlink_resolves_to_where_it_points() {
        let (_tmp, root) = project("link-dangling");
        symlink("docs/later.md", root.display().join("later")).unwrap();
        let t = root.resolve_for_write("later").unwrap();
        assert_eq!(t.real, root.display().join("docs/later.md"));
        assert!(!t.exists);
    }

    #[test]
    fn paths_under_git_are_refused() {
        let (_tmp, root) = project("git");
        fs::create_dir_all(root.display().join(".git/hooks")).unwrap();
        assert_eq!(
            refused(&root, ".git/hooks/pre-commit"),
            "error: .git/hooks/pre-commit is under .git, which rig does not write to"
        );
        assert_eq!(
            refused(&root, "sub/.git/config"),
            "error: sub/.git/config is under .git, which rig does not write to"
        );
        assert_eq!(
            refused(&root, ".GIT/x"),
            "error: .GIT/x is under .git, which rig does not write to"
        );
    }

    #[test]
    fn a_symlink_into_git_is_refused() {
        let (_tmp, root) = project("git-link");
        fs::create_dir_all(root.display().join(".git/hooks")).unwrap();
        symlink(".git/hooks", root.display().join("hooks")).unwrap();
        let e = refused(&root, "hooks/pre-commit");
        assert!(e.contains("is under .git"), "{e}");
    }

    #[test]
    fn a_file_named_like_git_is_not_git() {
        let (_tmp, root) = project("gitlike");
        assert!(root.resolve_for_write(".gitignore").is_ok());
        assert!(root.resolve_for_write("x.git/y").is_ok());
    }

    #[test]
    fn an_existing_directory_is_refused() {
        let (_tmp, root) = project("dir");
        assert_eq!(refused(&root, "src"), "error: src is a directory");
        assert_eq!(refused(&root, "."), "error: . is a directory");
    }

    #[test]
    fn a_symlink_loop_is_an_error_not_a_hang() {
        let (_tmp, root) = project("loop");
        symlink("b", root.display().join("a")).unwrap();
        symlink("a", root.display().join("b")).unwrap();
        let e = refused(&root, "a/file");
        assert!(e.starts_with("error: "), "{e}");
        assert!(
            e.contains(&format!("more than {MAX_LINKS} symlinks")),
            "{e}"
        );
    }

    #[test]
    fn a_link_to_itself_is_an_error() {
        let (_tmp, root) = project("self-loop");
        symlink("me", root.display().join("me")).unwrap();
        assert!(refused(&root, "me").contains("symlinks"));
    }

    #[test]
    fn a_root_given_through_a_symlink_equals_its_resolved_form() {
        let tmp = TempDir::new("root-link");
        let real = tmp.0.join("real");
        fs::create_dir_all(&real).unwrap();
        symlink(&real, tmp.0.join("via")).unwrap();
        let through_link = Root::new(&tmp.0.join("via")).unwrap();
        let direct = Root::new(&real).unwrap();
        assert_eq!(through_link, direct);
        // No component of the resolved root is a symlink any more.
        let mut p = PathBuf::new();
        for c in through_link.display().components() {
            p.push(c);
            assert!(
                !fs::symlink_metadata(&p).unwrap().file_type().is_symlink(),
                "{}",
                p.display()
            );
        }
    }

    #[test]
    fn a_root_must_be_absolute_and_exist() {
        assert!(Root::new(Path::new("relative")).is_err());
        assert!(Root::new(Path::new("/no/such/rig/dir")).is_err());
    }
}
