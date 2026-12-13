//! The file tools that change files (D19–D23): `write_file` and `edit_file`, through a shared
//! `WriteBudget` and `write_atomic`. Each write is checked (`Root::resolve_for_write`, the
//! size limits, the budget) before the user is asked, so a refused path or an oversized
//! write is never shown as a question.

use std::cell::Cell;
use std::ffi::OsString;
use std::fs::{self, OpenOptions};
use std::io::{self, Read, Write};
use std::path::Path;
use std::time::{Duration, Instant};

use super::confirm::{CANNOT_ASK_WRITE, Confirm, DECLINED_WRITE, Decision, Request};
use super::paths::{Root, Target};
use super::{Output, Tool, string_arg};
use crate::agent::NOT_RUN;
use crate::api::ToolSchema;

/// Temporary file names tried beside a target before giving up.
const TEMP_ATTEMPTS: u32 = 16;

/// The bytes the file tools may still write in this run (D23), shared by both tools.
/// Only bytes actually written are charged.
pub struct WriteBudget {
    used: Cell<u64>,
    limit: u64,
}

impl WriteBudget {
    pub fn new(limit: u64) -> WriteBudget {
        WriteBudget {
            used: Cell::new(0),
            limit,
        }
    }

    /// Starts over, for the next run.
    pub fn reset(&self) {
        self.used.set(0);
    }

    /// Bytes written so far.
    pub fn used(&self) -> u64 {
        self.used.get()
    }

    /// Whether `n` more bytes fit, as the tool's error text if not.
    fn check(&self, n: u64) -> Result<(), String> {
        let left = self.limit - self.used.get();
        if n > left {
            return Err(format!(
                "error: the write budget for this run ({}) is used up; {left} bytes left",
                size(self.limit)
            ));
        }
        Ok(())
    }

    /// Records `n` bytes written.
    fn charge(&self, n: u64) {
        self.used.set((self.used.get() + n).min(self.limit));
    }
}

/// Write `bytes` to `target` atomically, as `write_atomic_path` does.
pub fn write_atomic(target: &Target, bytes: &[u8]) -> io::Result<()> {
    write_atomic_path(&target.real, bytes)
}

/// Write `bytes` to `path` atomically: create the missing parent directories, write a
/// temporary file `.<name>.rig-<k>` beside it (`create_new`; k < 16 attempts), copy the
/// old file's permissions onto it (an error there is ignored), sync, rename over the
/// path. On any error the temporary file is removed.
pub fn write_atomic_path(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let (Some(parent), Some(name)) = (path.parent(), path.file_name()) else {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "not a file path",
        ));
    };
    fs::create_dir_all(parent)?;
    for k in 0..TEMP_ATTEMPTS {
        let mut temp_name = OsString::from(".");
        temp_name.push(name);
        temp_name.push(format!(".rig-{k}"));
        let temp = parent.join(temp_name);
        let mut file = match OpenOptions::new().write(true).create_new(true).open(&temp) {
            Ok(f) => f,
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        };
        let written = (|| {
            file.write_all(bytes)?;
            if let Ok(old) = fs::metadata(path) {
                let _ = fs::set_permissions(&temp, old.permissions());
            }
            file.sync_all()?;
            drop(file);
            fs::rename(&temp, path)
        })();
        if written.is_err() {
            let _ = fs::remove_file(&temp);
        }
        return written;
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        format!("{TEMP_ATTEMPTS} temporary files beside it already exist"),
    ))
}

/// The `write_file` tool: creates or replaces a whole file under the root.
pub struct WriteFile<'a> {
    root: &'a Root,
    budget: &'a WriteBudget,
    confirm: &'a mut dyn Confirm,
    max_file: usize,
    granted: bool,
    paused: Duration,
}

impl<'a> WriteFile<'a> {
    pub fn new(
        root: &'a Root,
        budget: &'a WriteBudget,
        confirm: &'a mut dyn Confirm,
        max_file: usize,
    ) -> WriteFile<'a> {
        WriteFile {
            root,
            budget,
            confirm,
            max_file,
            granted: false,
            paused: Duration::ZERO,
        }
    }

    /// Whether `--yes=write` lets changes through without asking; the description then
    /// does not promise that the user confirms them.
    pub fn granted(mut self, granted: bool) -> WriteFile<'a> {
        self.granted = granted;
        self
    }
}

impl Tool for WriteFile<'_> {
    fn name(&self) -> &'static str {
        "write_file"
    }

    fn schema(&self) -> ToolSchema {
        let description = format!(
            "Write a whole file: create it, or replace it if it exists. Missing parent \
             directories are created. At most {} per file. {}",
            size(self.max_file as u64),
            where_rule(self.root, self.granted),
        );
        ToolSchema::function(
            "write_file",
            &description,
            serde_json::json!({
                "type": "object",
                "properties": {
                    "path": {"type": "string", "description": "The file to write, relative to the working directory."},
                    "content": {"type": "string", "description": "The file's entire new content."}
                },
                "required": ["path", "content"],
            }),
        )
    }

    fn run(&mut self, arguments: &serde_json::Value) -> Output {
        let (path, content) = match (
            string_arg(arguments, "path"),
            string_arg(arguments, "content"),
        ) {
            (Ok(p), Ok(c)) => (p, c),
            (Err(e), _) | (_, Err(e)) => return e,
        };
        let target = match self.root.resolve_for_write(path) {
            Ok(t) => t,
            Err(e) => return Output::from(e),
        };
        if content.len() > self.max_file {
            return Output::from(format!(
                "error: the content is {} bytes, over the limit of {} for one file",
                content.len(),
                size(self.max_file as u64)
            ));
        }
        let len = content.len() as u64;
        if let Err(e) = self.budget.check(len) {
            return Output::from(e);
        }
        let replaces = if target.exists {
            fs::metadata(&target.real).ok().map(|m| m.len())
        } else {
            None
        };
        let request = Request::Write {
            path: &target.shown,
            replaces,
            content,
        };
        if let Err(refused) = ask(self.confirm, &mut self.paused, &request) {
            return refused;
        }
        if let Err(e) = write_atomic(&target, content.as_bytes()) {
            return Output::from(format!("error: cannot write {}: {e}", target.shown));
        }
        self.budget.charge(len);
        Output::from(match replaces {
            None => format!("wrote {len} bytes to {} (new file)", target.shown),
            Some(old) => format!(
                "wrote {len} bytes to {} (replaced {old} bytes)",
                target.shown
            ),
        })
    }

    fn take_paused(&mut self) -> Duration {
        std::mem::take(&mut self.paused)
    }
}

/// The `edit_file` tool: replaces text that occurs exactly once in a file under the root.
pub struct EditFile<'a> {
    root: &'a Root,
    budget: &'a WriteBudget,
    confirm: &'a mut dyn Confirm,
    max_file: usize,
    granted: bool,
    paused: Duration,
}

impl<'a> EditFile<'a> {
    pub fn new(
        root: &'a Root,
        budget: &'a WriteBudget,
        confirm: &'a mut dyn Confirm,
        max_file: usize,
    ) -> EditFile<'a> {
        EditFile {
            root,
            budget,
            confirm,
            max_file,
            granted: false,
            paused: Duration::ZERO,
        }
    }

    /// Whether `--yes=write` lets changes through without asking; the description then
    /// does not promise that the user confirms them.
    pub fn granted(mut self, granted: bool) -> EditFile<'a> {
        self.granted = granted;
        self
    }

    /// The file's text, read with a cap: refused from its metadata when it is over
    /// `max_file`, and read with `take(max_file + 1)` in case it grew since.
    fn load(&self, target: &Target) -> Result<String, String> {
        let shown = &target.shown;
        let too_big = |n: u64| {
            format!(
                "error: {shown} is {n} bytes, over the limit of {} for a file to edit",
                size(self.max_file as u64)
            )
        };
        if !target.exists {
            return Err(format!("error: {shown} does not exist"));
        }
        let meta =
            fs::metadata(&target.real).map_err(|e| format!("error: cannot read {shown}: {e}"))?;
        // A FIFO or a device could block or never end: only regular files are read.
        if !meta.is_file() {
            return Err(format!("error: {shown} is not a regular file"));
        }
        if meta.len() > self.max_file as u64 {
            return Err(too_big(meta.len()));
        }
        let mut bytes = Vec::new();
        fs::File::open(&target.real)
            .and_then(|f| f.take(self.max_file as u64 + 1).read_to_end(&mut bytes))
            .map_err(|e| format!("error: cannot read {shown}: {e}"))?;
        if bytes.len() > self.max_file {
            return Err(too_big(bytes.len() as u64));
        }
        String::from_utf8(bytes).map_err(|_| {
            format!("error: {shown} is not valid UTF-8; edit_file changes only text files")
        })
    }
}

impl Tool for EditFile<'_> {
    fn name(&self) -> &'static str {
        "edit_file"
    }

    fn schema(&self) -> ToolSchema {
        let description = format!(
            "Edit a file: replace old_text with new_text. old_text must occur exactly once in \
             the file, character for character, including whitespace and indentation; \
             include enough surrounding lines to make it unique. Read the file first. Files \
             of at most {}. {}",
            size(self.max_file as u64),
            where_rule(self.root, self.granted),
        );
        ToolSchema::function(
            "edit_file",
            &description,
            serde_json::json!({
                "type": "object",
                "properties": {
                    "path": {"type": "string", "description": "The file to edit, relative to the working directory."},
                    "old_text": {"type": "string", "description": "The exact text to replace; it must occur once in the file."},
                    "new_text": {"type": "string", "description": "The text to put in its place; empty deletes old_text."}
                },
                "required": ["path", "old_text", "new_text"],
            }),
        )
    }

    fn run(&mut self, arguments: &serde_json::Value) -> Output {
        let (path, old_text, new_text) = match (
            string_arg(arguments, "path"),
            string_arg(arguments, "old_text"),
            string_arg(arguments, "new_text"),
        ) {
            (Ok(p), Ok(o), Ok(n)) => (p, o, n),
            (Err(e), _, _) | (_, Err(e), _) | (_, _, Err(e)) => return e,
        };
        if old_text.is_empty() {
            return Output::from("error: old_text is empty; give the text to replace".to_owned());
        }
        let target = match self.root.resolve_for_write(path) {
            Ok(t) => t,
            Err(e) => return Output::from(e),
        };
        let text = match self.load(&target) {
            Ok(t) => t,
            Err(e) => return Output::from(e),
        };
        let at = match occurrences(&text, old_text) {
            (_, 0) => {
                return Output::from(format!("error: old_text not found in {}", target.shown));
            }
            (at, 1) => at,
            (_, n) => {
                return Output::from(format!(
                    "error: old_text occurs {n} times in {}; include more of the surrounding \
                     text so it occurs once",
                    target.shown
                ));
            }
        };
        let old_len = text.len();
        let new_len = old_len - old_text.len() + new_text.len();
        if new_len > self.max_file {
            return Output::from(format!(
                "error: the edited file would be {new_len} bytes, over the limit of {} for one \
                 file",
                size(self.max_file as u64)
            ));
        }
        if let Err(e) = self.budget.check(new_len as u64) {
            return Output::from(e);
        }
        let request = Request::Edit {
            path: &target.shown,
            old_text,
            new_text,
        };
        if let Err(refused) = ask(self.confirm, &mut self.paused, &request) {
            return refused;
        }
        let mut edited = String::with_capacity(new_len);
        edited.push_str(&text[..at]);
        edited.push_str(new_text);
        edited.push_str(&text[at + old_text.len()..]);
        drop(text);
        if let Err(e) = write_atomic(&target, edited.as_bytes()) {
            return Output::from(format!("error: cannot write {}: {e}", target.shown));
        }
        self.budget.charge(new_len as u64);
        Output::from(format!(
            "edited {}: {old_len} → {new_len} bytes",
            target.shown
        ))
    }

    fn take_paused(&mut self) -> Duration {
        std::mem::take(&mut self.paused)
    }
}

/// Where `needle` (not empty) first occurs in `haystack`, and how many times it occurs,
/// overlapping occurrences included: in `aaa`, `aa` occurs twice, so it is ambiguous.
fn occurrences(haystack: &str, needle: &str) -> (usize, usize) {
    let step = needle.chars().next().map_or(1, char::len_utf8);
    let (mut first, mut count, mut from) = (0, 0, 0);
    while let Some(i) = haystack[from..].find(needle) {
        if count == 0 {
            first = from + i;
        }
        count += 1;
        // Every match starts with the needle's first char, so this is a char boundary.
        from += i + step;
    }
    (first, count)
}

/// Asks about `request`, adding the time spent to `paused`; a refusal is the tool's result.
fn ask(confirm: &mut dyn Confirm, paused: &mut Duration, request: &Request) -> Result<(), Output> {
    let asked = Instant::now();
    let decision = confirm.confirm(request);
    *paused += asked.elapsed();
    match decision {
        Decision::Yes => Ok(()),
        Decision::No => Err(Output::from(DECLINED_WRITE.to_owned())),
        Decision::CannotAsk => Err(Output::from(CANNOT_ASK_WRITE.to_owned())),
        Decision::Interrupted => Err(Output::from(NOT_RUN.to_owned())),
    }
}

/// The sentences the file tools' descriptions share: where they write, and, unless
/// writes are granted, that the user is asked.
fn where_rule(root: &Root, granted: bool) -> String {
    let mut rule = format!(
        "Paths are relative to {}; rig only writes under it, and never under .git.",
        root.display().display()
    );
    if !granted {
        rule.push_str(" The user confirms each change first and may refuse.");
    }
    rule
}

/// `4 MiB`, `512 KiB`, or `1000 bytes`: the largest unit that divides `n` exactly.
fn size(n: u64) -> String {
    const KIB: u64 = 1024;
    const MIB: u64 = 1024 * 1024;
    match n {
        0 => "0 bytes".to_owned(),
        n if n % MIB == 0 => format!("{} MiB", n / MIB),
        n if n % KIB == 0 => format!("{} KiB", n / KIB),
        n => format!("{n} bytes"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::os::unix::fs::{PermissionsExt, symlink};
    use std::path::{Path, PathBuf};

    /// A fresh directory under the system temp dir, removed when dropped.
    struct TempDir(PathBuf);

    impl TempDir {
        fn new(name: &str) -> TempDir {
            let dir = std::env::temp_dir().join(format!("rig-write-{}-{name}", std::process::id()));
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

    /// Answers from a list and records every request's path, and an edit's texts.
    struct FakeConfirm {
        answers: Vec<Decision>,
        asked: Vec<String>,
        edits: Vec<(String, String)>,
    }

    impl Confirm for FakeConfirm {
        fn confirm(&mut self, request: &Request) -> Decision {
            match request {
                Request::Write { path, .. } => self.asked.push((*path).to_owned()),
                Request::Edit {
                    path,
                    old_text,
                    new_text,
                } => {
                    self.asked.push((*path).to_owned());
                    self.edits
                        .push(((*old_text).to_owned(), (*new_text).to_owned()));
                }
                Request::Command { .. } => panic!("the file tools never ask about commands"),
            }
            self.answers.remove(0)
        }
    }

    fn confirm(answers: &[Decision]) -> FakeConfirm {
        FakeConfirm {
            answers: answers.to_vec(),
            asked: Vec::new(),
            edits: Vec::new(),
        }
    }

    const MAX_FILE: usize = 64;

    fn setup(name: &str) -> (TempDir, Root) {
        let tmp = TempDir::new(name);
        let root = Root::new(&tmp.0).unwrap();
        (tmp, root)
    }

    fn write(
        root: &Root,
        budget: &WriteBudget,
        c: &mut FakeConfirm,
        path: &str,
        content: &str,
    ) -> String {
        WriteFile::new(root, budget, c, MAX_FILE)
            .run(&json!({ "path": path, "content": content }))
            .text
    }

    /// The names in `dir` that look like rig's temporary files.
    fn temp_files(dir: &Path) -> Vec<String> {
        fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|n| n.contains(".rig-"))
            .collect()
    }

    #[test]
    fn a_reset_budget_starts_over() {
        let budget = WriteBudget::new(10);
        budget.charge(10);
        assert!(budget.check(1).is_err());
        budget.reset();
        assert_eq!(budget.used(), 0);
        assert!(budget.check(10).is_ok());
    }

    #[test]
    fn a_new_file_with_missing_parents() {
        let (_tmp, root) = setup("new");
        let budget = WriteBudget::new(1024);
        let mut c = confirm(&[Decision::Yes]);
        let out = write(&root, &budget, &mut c, "notes/a/todo.md", "# Todo\n");
        assert_eq!(out, "wrote 7 bytes to notes/a/todo.md (new file)");
        assert_eq!(c.asked, ["notes/a/todo.md"]);
        let dir = root.display().join("notes/a");
        assert_eq!(fs::read_to_string(dir.join("todo.md")).unwrap(), "# Todo\n");
        assert!(temp_files(&dir).is_empty());
        assert_eq!(budget.used(), 7);
    }

    #[test]
    fn replacing_a_file_keeps_its_mode() {
        let (_tmp, root) = setup("mode");
        let file = root.display().join("run.sh");
        fs::write(&file, "old contents\n").unwrap();
        fs::set_permissions(&file, fs::Permissions::from_mode(0o755)).unwrap();
        let budget = WriteBudget::new(1024);
        let mut c = confirm(&[Decision::Yes]);
        let out = write(&root, &budget, &mut c, "run.sh", "#!/bin/sh\n");
        assert_eq!(out, "wrote 10 bytes to run.sh (replaced 13 bytes)");
        assert_eq!(fs::read_to_string(&file).unwrap(), "#!/bin/sh\n");
        assert_eq!(
            fs::metadata(&file).unwrap().permissions().mode() & 0o777,
            0o755
        );
        assert!(temp_files(root.display()).is_empty());
    }

    #[test]
    fn writing_through_a_symlink_changes_the_target_and_keeps_the_link() {
        let (_tmp, root) = setup("link");
        fs::create_dir(root.display().join("docs")).unwrap();
        fs::write(root.display().join("docs/real.md"), "old\n").unwrap();
        symlink("docs/real.md", root.display().join("link.md")).unwrap();
        let budget = WriteBudget::new(1024);
        let mut c = confirm(&[Decision::Yes]);
        let out = write(&root, &budget, &mut c, "link.md", "new\n");
        assert_eq!(out, "wrote 4 bytes to docs/real.md (replaced 4 bytes)");
        let link = root.display().join("link.md");
        assert!(
            fs::symlink_metadata(&link)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert_eq!(fs::read_link(&link).unwrap(), Path::new("docs/real.md"));
        assert_eq!(
            fs::read_to_string(root.display().join("docs/real.md")).unwrap(),
            "new\n"
        );
    }

    #[test]
    fn a_failed_write_leaves_no_temporary_file() {
        let (_tmp, root) = setup("fail");
        // Renaming a file over a non-empty directory fails after the temporary file exists.
        fs::create_dir_all(root.display().join("dir/inner")).unwrap();
        let target = Target {
            real: root.display().join("dir"),
            shown: "dir".into(),
            exists: true,
        };
        assert!(write_atomic(&target, b"x").is_err());
        assert!(
            temp_files(root.display()).is_empty(),
            "{:?}",
            temp_files(root.display())
        );
        // A parent that is a file fails before any temporary file is made.
        fs::write(root.display().join("plain"), "x").unwrap();
        let target = Target {
            real: root.display().join("plain/f"),
            shown: "plain/f".into(),
            exists: false,
        };
        assert!(write_atomic(&target, b"x").is_err());
        assert!(temp_files(root.display()).is_empty());
    }

    #[test]
    fn a_taken_temporary_name_is_skipped() {
        let (_tmp, root) = setup("taken");
        fs::write(root.display().join(".a.rig-0"), "someone else's").unwrap();
        let target = root.resolve_for_write("a").unwrap();
        write_atomic(&target, b"mine").unwrap();
        assert_eq!(
            fs::read_to_string(root.display().join("a")).unwrap(),
            "mine"
        );
        assert_eq!(
            fs::read_to_string(root.display().join(".a.rig-0")).unwrap(),
            "someone else's"
        );
        assert_eq!(temp_files(root.display()), [".a.rig-0"]);
    }

    #[test]
    fn all_temporary_names_taken_is_an_error_not_a_loop() {
        let (_tmp, root) = setup("all-taken");
        for k in 0..TEMP_ATTEMPTS {
            fs::write(root.display().join(format!(".a.rig-{k}")), "").unwrap();
        }
        let target = root.resolve_for_write("a").unwrap();
        let e = write_atomic(&target, b"x").unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::AlreadyExists);
        assert!(!root.display().join("a").exists());
    }

    #[test]
    fn content_over_max_file_is_refused_before_asking() {
        let (_tmp, root) = setup("too-big");
        let budget = WriteBudget::new(1024);
        let mut c = confirm(&[]);
        let out = write(&root, &budget, &mut c, "big", &"x".repeat(MAX_FILE + 1));
        assert_eq!(
            out,
            "error: the content is 65 bytes, over the limit of 64 bytes for one file"
        );
        assert!(c.asked.is_empty());
        assert!(!root.display().join("big").exists());
        // Exactly the limit is fine.
        let mut c = confirm(&[Decision::Yes]);
        let out = write(&root, &budget, &mut c, "big", &"x".repeat(MAX_FILE));
        assert!(out.starts_with("wrote 64 bytes"), "{out}");
    }

    #[test]
    fn a_used_up_budget_is_refused_before_asking() {
        let (_tmp, root) = setup("budget");
        let budget = WriteBudget::new(10);
        let mut c = confirm(&[Decision::Yes]);
        assert!(write(&root, &budget, &mut c, "a", "1234567").starts_with("wrote 7"));
        let out = write(&root, &budget, &mut c, "b", "1234");
        assert_eq!(
            out,
            "error: the write budget for this run (10 bytes) is used up; 3 bytes left"
        );
        assert_eq!(c.asked, ["a"]);
        assert!(!root.display().join("b").exists());
        assert_eq!(budget.used(), 7);
    }

    #[test]
    fn a_decline_and_cannot_ask_write_nothing_and_charge_nothing() {
        let (_tmp, root) = setup("declined");
        let budget = WriteBudget::new(1024);
        let mut c = confirm(&[Decision::No, Decision::CannotAsk]);
        assert_eq!(write(&root, &budget, &mut c, "a", "x"), DECLINED_WRITE);
        assert_eq!(write(&root, &budget, &mut c, "a", "x"), CANNOT_ASK_WRITE);
        assert_eq!(c.asked, ["a", "a"]);
        assert!(!root.display().join("a").exists());
        assert_eq!(budget.used(), 0);
    }

    #[test]
    fn a_failed_write_charges_nothing() {
        let (_tmp, root) = setup("fail-charge");
        // A read-only directory: resolving and asking succeed, the write itself fails.
        let dir = root.display().join("ro");
        fs::create_dir(&dir).unwrap();
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o555)).unwrap();
        let budget = WriteBudget::new(1024);
        let mut c = confirm(&[Decision::Yes]);
        let out = write(&root, &budget, &mut c, "ro/f", "abc");
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(out.starts_with("error: cannot write ro/f: "), "{out}");
        assert_eq!(c.asked, ["ro/f"]);
        assert_eq!(budget.used(), 0);
        assert!(temp_files(&dir).is_empty());
    }

    #[test]
    fn refused_paths_are_not_asked_about() {
        let (_tmp, root) = setup("refused");
        let budget = WriteBudget::new(1024);
        let mut c = confirm(&[]);
        let out = write(&root, &budget, &mut c, "../outside", "x");
        assert!(out.contains("is outside the working directory"), "{out}");
        let out = write(&root, &budget, &mut c, ".git/config", "x");
        assert!(out.contains("is under .git"), "{out}");
        assert!(c.asked.is_empty());
    }

    #[test]
    fn missing_arguments_ask_nothing() {
        let (_tmp, root) = setup("args");
        let budget = WriteBudget::new(1024);
        let mut c = confirm(&[]);
        let mut tool = WriteFile::new(&root, &budget, &mut c, MAX_FILE);
        assert_eq!(
            tool.run(&json!({"path": "a"})).text,
            "error: missing string argument `content`"
        );
        assert_eq!(
            tool.run(&json!({"content": "a"})).text,
            "error: missing string argument `path`"
        );
        assert!(c.asked.is_empty());
    }

    #[test]
    fn schema_names_the_root_and_the_limit() {
        let (_tmp, root) = setup("schema");
        let budget = WriteBudget::new(1024);
        let mut c = confirm(&[]);
        let tool = WriteFile::new(&root, &budget, &mut c, 512 * 1024);
        let v = serde_json::to_value(tool.schema()).unwrap();
        assert_eq!(v["function"]["name"], "write_file");
        let d = v["function"]["description"].as_str().unwrap();
        assert!(
            d.contains(&format!("relative to {};", root.display().display())),
            "{d}"
        );
        assert!(
            d.contains("512 KiB") && d.contains("never under .git"),
            "{d}"
        );
        assert_eq!(
            v["function"]["parameters"]["required"],
            json!(["path", "content"])
        );
    }

    fn edit(
        root: &Root,
        budget: &WriteBudget,
        c: &mut FakeConfirm,
        path: &str,
        old_text: &str,
        new_text: &str,
    ) -> String {
        EditFile::new(root, budget, c, MAX_FILE)
            .run(&json!({ "path": path, "old_text": old_text, "new_text": new_text }))
            .text
    }

    #[test]
    fn one_match_is_replaced_and_the_rest_is_byte_identical() {
        let (_tmp, root) = setup("edit-one");
        let before = "fn main() {\n    let x = 1;\n}\n\u{e9}\r\n";
        fs::write(root.display().join("m.rs"), before).unwrap();
        let budget = WriteBudget::new(1024);
        let mut c = confirm(&[Decision::Yes]);
        let out = edit(&root, &budget, &mut c, "m.rs", "x = 1", "x = 22");
        assert_eq!(out, "edited m.rs: 33 → 34 bytes");
        assert_eq!(
            fs::read(root.display().join("m.rs")).unwrap(),
            "fn main() {\n    let x = 22;\n}\n\u{e9}\r\n".as_bytes()
        );
        assert_eq!(budget.used(), 34);
        assert!(temp_files(root.display()).is_empty());
    }

    #[test]
    fn the_prompt_shows_the_old_and_new_text() {
        let (_tmp, root) = setup("edit-prompt");
        fs::write(root.display().join("a.txt"), "one\ntwo\n").unwrap();
        let budget = WriteBudget::new(1024);
        let mut c = confirm(&[Decision::Yes]);
        edit(&root, &budget, &mut c, "a.txt", "two\n", "");
        assert_eq!(c.asked, ["a.txt"]);
        assert_eq!(c.edits, [("two\n".to_owned(), String::new())]);
        assert_eq!(
            fs::read_to_string(root.display().join("a.txt")).unwrap(),
            "one\n"
        );
    }

    #[test]
    fn zero_and_three_matches_change_nothing() {
        let (_tmp, root) = setup("edit-count");
        let before = "a = 1\na = 1\na = 1\n";
        fs::write(root.display().join("f"), before).unwrap();
        let budget = WriteBudget::new(1024);
        let mut c = confirm(&[]);
        assert_eq!(
            edit(&root, &budget, &mut c, "f", "b = 1", "b = 2"),
            "error: old_text not found in f"
        );
        assert_eq!(
            edit(&root, &budget, &mut c, "f", "a = 1", "a = 2"),
            "error: old_text occurs 3 times in f; include more of the surrounding text so it \
             occurs once"
        );
        assert!(c.asked.is_empty());
        assert_eq!(
            fs::read_to_string(root.display().join("f")).unwrap(),
            before
        );
        assert_eq!(budget.used(), 0);
    }

    #[test]
    fn overlapping_matches_count_as_ambiguous() {
        assert_eq!(occurrences("aaa", "aa"), (0, 2));
        assert_eq!(occurrences("xé é", "é"), (1, 2));
        assert_eq!(occurrences("abc", "c"), (2, 1));
        assert_eq!(occurrences("abc", "d").1, 0);
    }

    #[test]
    fn an_empty_old_text_is_an_error() {
        let (_tmp, root) = setup("edit-empty");
        fs::write(root.display().join("f"), "x").unwrap();
        let budget = WriteBudget::new(1024);
        let mut c = confirm(&[]);
        assert_eq!(
            edit(&root, &budget, &mut c, "f", "", "y"),
            "error: old_text is empty; give the text to replace"
        );
        assert!(c.asked.is_empty());
    }

    #[test]
    fn a_file_over_max_file_is_refused_without_reading_it() {
        let (_tmp, root) = setup("edit-sparse");
        // 16 GiB of holes: reading it would take minutes and the memory to hold it.
        let file = fs::File::create(root.display().join("huge")).unwrap();
        file.set_len(1 << 34).unwrap();
        let budget = WriteBudget::new(1024);
        let mut c = confirm(&[]);
        let start = Instant::now();
        let out = edit(&root, &budget, &mut c, "huge", "x", "y");
        assert_eq!(
            out,
            "error: huge is 17179869184 bytes, over the limit of 64 bytes for a file to edit"
        );
        assert!(start.elapsed() < Duration::from_secs(1));
        assert!(c.asked.is_empty());
    }

    #[test]
    fn a_result_over_max_file_is_refused() {
        let (_tmp, root) = setup("edit-grow");
        let before = "x".repeat(MAX_FILE - 2) + "ab";
        fs::write(root.display().join("f"), &before).unwrap();
        let budget = WriteBudget::new(1024);
        let mut c = confirm(&[Decision::Yes]);
        assert_eq!(
            edit(&root, &budget, &mut c, "f", "ab", "abc"),
            "error: the edited file would be 65 bytes, over the limit of 64 bytes for one file"
        );
        assert!(c.asked.is_empty());
        assert_eq!(
            fs::read_to_string(root.display().join("f")).unwrap(),
            before
        );
        // Exactly the limit is fine.
        let out = edit(&root, &budget, &mut c, "f", "xab", "xyz");
        assert_eq!(out, "edited f: 64 → 64 bytes");
    }

    #[test]
    fn invalid_utf8_is_refused() {
        let (_tmp, root) = setup("edit-utf8");
        fs::write(root.display().join("bin"), b"ab\xffcd").unwrap();
        let budget = WriteBudget::new(1024);
        let mut c = confirm(&[]);
        assert_eq!(
            edit(&root, &budget, &mut c, "bin", "ab", "x"),
            "error: bin is not valid UTF-8; edit_file changes only text files"
        );
        assert_eq!(fs::read(root.display().join("bin")).unwrap(), b"ab\xffcd");
    }

    #[test]
    fn a_missing_file_and_a_fifo_are_errors() {
        let (_tmp, root) = setup("edit-missing");
        let budget = WriteBudget::new(1024);
        let mut c = confirm(&[]);
        assert_eq!(
            edit(&root, &budget, &mut c, "nope", "a", "b"),
            "error: nope does not exist"
        );
        let fifo = root.display().join("pipe");
        let made = std::process::Command::new("mkfifo")
            .arg(&fifo)
            .status()
            .unwrap();
        assert!(made.success());
        // Opening a FIFO for reading would block until a writer comes.
        assert_eq!(
            edit(&root, &budget, &mut c, "pipe", "a", "b"),
            "error: pipe is not a regular file"
        );
        assert!(c.asked.is_empty());
    }

    #[test]
    fn a_declined_edit_and_the_budget_change_nothing() {
        let (_tmp, root) = setup("edit-declined");
        fs::write(root.display().join("f"), "hello").unwrap();
        let budget = WriteBudget::new(1024);
        let mut c = confirm(&[Decision::No, Decision::CannotAsk]);
        assert_eq!(edit(&root, &budget, &mut c, "f", "h", "j"), DECLINED_WRITE);
        assert_eq!(
            edit(&root, &budget, &mut c, "f", "h", "j"),
            CANNOT_ASK_WRITE
        );
        assert_eq!(budget.used(), 0);
        // The whole new file is charged, so a budget smaller than it refuses before asking.
        let small = WriteBudget::new(4);
        let mut c = confirm(&[]);
        assert_eq!(
            edit(&root, &small, &mut c, "f", "h", "j"),
            "error: the write budget for this run (4 bytes) is used up; 4 bytes left"
        );
        assert!(c.asked.is_empty());
        assert_eq!(
            fs::read_to_string(root.display().join("f")).unwrap(),
            "hello"
        );
    }

    #[test]
    fn granted_file_tools_do_not_promise_a_prompt() {
        let (_tmp, root) = setup("granted-schema");
        let budget = WriteBudget::new(1024);
        let description = |tool: &dyn Tool| {
            let v = serde_json::to_value(tool.schema()).unwrap();
            v["function"]["description"].as_str().unwrap().to_owned()
        };
        let (mut c1, mut c2) = (confirm(&[]), confirm(&[]));
        let w = WriteFile::new(&root, &budget, &mut c1, MAX_FILE);
        let e = EditFile::new(&root, &budget, &mut c2, MAX_FILE);
        assert!(description(&w).ends_with("The user confirms each change first and may refuse."));
        assert!(description(&e).ends_with("The user confirms each change first and may refuse."));
        let (w, e) = (w.granted(true), e.granted(true));
        for d in [description(&w), description(&e)] {
            assert!(d.ends_with("never under .git."), "{d}");
        }
    }

    #[test]
    fn edit_schema_names_the_root_and_the_arguments() {
        let (_tmp, root) = setup("edit-schema");
        let budget = WriteBudget::new(1024);
        let mut c = confirm(&[]);
        let tool = EditFile::new(&root, &budget, &mut c, 512 * 1024);
        let v = serde_json::to_value(tool.schema()).unwrap();
        assert_eq!(v["function"]["name"], "edit_file");
        let d = v["function"]["description"].as_str().unwrap();
        assert!(d.contains("exactly once") && d.contains("512 KiB"), "{d}");
        assert!(
            d.contains(&format!("relative to {};", root.display().display())),
            "{d}"
        );
        assert_eq!(
            v["function"]["parameters"]["required"],
            json!(["path", "old_text", "new_text"])
        );
    }

    #[test]
    fn sizes_use_the_largest_exact_unit() {
        assert_eq!(size(4 * 1024 * 1024), "4 MiB");
        assert_eq!(size(512 * 1024), "512 KiB");
        assert_eq!(size(1000), "1000 bytes");
    }
}
