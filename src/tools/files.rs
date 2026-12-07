//! `read_file` and `list_dir`: read-only, bounded, paths used as given (relative to the
//! working directory, no sandbox in M0).

use std::collections::BinaryHeap;
use std::fs::{self, File};
use std::io::Read;
use std::path::Path;

use super::{Output, Tool, path_schema, string_arg};
use crate::api::ToolSchema;

/// Entries `list_dir` shows; the rest are counted.
pub const MAX_ENTRIES: usize = 200;

/// Reads a file's text. Reads at most `limit + 1` bytes, so a large file is never loaded
/// whole; the cut is reported with the file's full size.
pub struct ReadFile {
    limit: usize,
}

impl ReadFile {
    /// `limit` is the registry's `tool_output`: more than that is never shown.
    pub fn new(limit: usize) -> ReadFile {
        ReadFile { limit }
    }
}

impl Tool for ReadFile {
    fn name(&self) -> &'static str {
        "read_file"
    }

    fn schema(&self) -> ToolSchema {
        path_schema(
            "read_file",
            "Read a text file. Long files are cut, with a line saying how much is shown.",
            "The file's path, absolute or relative to the working directory.",
        )
    }

    fn run(&mut self, arguments: &serde_json::Value) -> Output {
        let path = match string_arg(arguments, "path") {
            Ok(p) => p,
            Err(e) => return e,
        };
        match read_start(Path::new(path), self.limit) {
            Ok(out) => out,
            Err(e) => Output::from(format!("error: cannot read {path}: {e}")),
        }
    }
}

fn read_start(path: &Path, limit: usize) -> Result<Output, String> {
    let file = File::open(path).map_err(|e| e.to_string())?;
    let meta = file.metadata().map_err(|e| e.to_string())?;
    if meta.is_dir() {
        return Err("it is a directory (use list_dir)".to_owned());
    }
    let mut bytes = Vec::with_capacity(meta.len().min(limit as u64 + 1) as usize);
    file.take(limit as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    // The file may have grown since `metadata`: never report less than was read.
    let full_len = meta.len().max(bytes.len() as u64);
    Ok(Output {
        text: String::from_utf8_lossy(&bytes).into_owned(),
        full_len,
    })
}

/// Lists a directory: one entry per line, sorted, directories ending in `/`, at most
/// [`MAX_ENTRIES`]. Only the first entries in sort order are kept while reading, so a
/// huge directory costs no more memory than a small one.
pub struct ListDir;

impl Tool for ListDir {
    fn name(&self) -> &'static str {
        "list_dir"
    }

    fn schema(&self) -> ToolSchema {
        path_schema(
            "list_dir",
            "List a directory's entries, sorted; directories end in `/`.",
            "The directory's path, absolute or relative to the working directory.",
        )
    }

    fn run(&mut self, arguments: &serde_json::Value) -> Output {
        let path = match string_arg(arguments, "path") {
            Ok(p) => p,
            Err(e) => return e,
        };
        Output::from(match list(Path::new(path)) {
            Ok(text) => text,
            Err(e) => format!("error: cannot list {path}: {e}"),
        })
    }
}

fn list(dir: &Path) -> Result<String, std::io::Error> {
    // A max-heap of the smallest names seen so far.
    let mut first: BinaryHeap<String> = BinaryHeap::with_capacity(MAX_ENTRIES + 1);
    let mut total = 0usize;
    for entry in fs::read_dir(dir)? {
        let name = entry?.file_name().to_string_lossy().into_owned();
        total += 1;
        if first.len() < MAX_ENTRIES {
            first.push(name);
        } else if first.peek().is_some_and(|max| name < *max) {
            first.pop();
            first.push(name);
        }
    }
    if total == 0 {
        return Ok("(empty directory)".to_owned());
    }
    let mut text = String::new();
    for name in first.into_sorted_vec() {
        text.push_str(&name);
        // Follows symlinks: a link to a directory is listed as one.
        if dir.join(&name).is_dir() {
            text.push('/');
        }
        text.push('\n');
    }
    if total > MAX_ENTRIES {
        text.push_str(&format!(
            "[truncated: {} more entries]",
            total - MAX_ENTRIES
        ));
    } else {
        text.pop();
    }
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::{FunctionCall, ToolCall};
    use crate::tools::Registry;
    use std::path::PathBuf;

    const LIMIT: usize = 16 * 1024;

    /// A fresh directory under the system temp dir, removed when dropped.
    struct TempDir(PathBuf);

    impl TempDir {
        fn new(name: &str) -> TempDir {
            let dir = std::env::temp_dir().join(format!("rig-test-{}-{name}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            TempDir(dir)
        }
        fn path(&self, name: &str) -> String {
            self.0.join(name).to_str().unwrap().to_owned()
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn run(tool: &str, path: &str) -> String {
        let args = serde_json::json!({ "path": path }).to_string();
        Registry::with_file_tools(LIMIT).run(&ToolCall {
            id: "call_1".into(),
            kind: "function".into(),
            function: FunctionCall {
                name: tool.into(),
                arguments: args,
            },
        })
    }

    #[test]
    fn small_file_is_read_whole() {
        let dir = TempDir::new("small");
        fs::write(dir.path("a.txt"), "hello\nworld\n").unwrap();
        assert_eq!(run("read_file", &dir.path("a.txt")), "hello\nworld\n");
    }

    #[test]
    fn file_of_exactly_the_limit_is_not_cut() {
        let dir = TempDir::new("exact");
        fs::write(dir.path("a"), "x".repeat(LIMIT)).unwrap();
        assert_eq!(run("read_file", &dir.path("a")).len(), LIMIT);
    }

    #[test]
    fn large_sparse_file_is_cut_with_its_full_size() {
        let dir = TempDir::new("sparse");
        let f = File::create(dir.path("big")).unwrap();
        f.set_len(64 * 1024 * 1024).unwrap();
        let out = run("read_file", &dir.path("big"));
        let (body, marker) = out.rsplit_once('\n').unwrap();
        assert_eq!(body.len(), LIMIT);
        assert!(body.bytes().all(|b| b == 0));
        assert_eq!(marker, "[truncated: 16384 of 67108864 bytes shown]");
    }

    #[test]
    fn invalid_utf8_is_replaced() {
        let dir = TempDir::new("utf8");
        fs::write(dir.path("a"), b"ok \xff end").unwrap();
        assert_eq!(run("read_file", &dir.path("a")), "ok \u{fffd} end");
    }

    #[test]
    fn missing_file_is_an_error_result() {
        let dir = TempDir::new("missing");
        let path = dir.path("nope.txt");
        let out = run("read_file", &path);
        assert!(
            out.starts_with(&format!("error: cannot read {path}: ")),
            "{out}"
        );
        let out = run("list_dir", &path);
        assert!(
            out.starts_with(&format!("error: cannot list {path}: ")),
            "{out}"
        );
    }

    #[test]
    fn directory_given_to_read_file_is_an_error_result() {
        let dir = TempDir::new("isdir");
        let path = dir.path("");
        assert_eq!(
            run("read_file", &path),
            format!("error: cannot read {path}: it is a directory (use list_dir)")
        );
    }

    #[test]
    fn list_dir_is_sorted_with_slash_on_directories() {
        let dir = TempDir::new("list");
        fs::write(dir.path("b.txt"), "").unwrap();
        fs::create_dir(dir.path("a_dir")).unwrap();
        fs::write(dir.path("C"), "").unwrap();
        assert_eq!(run("list_dir", &dir.path("")), "C\na_dir/\nb.txt");
    }

    #[test]
    fn empty_directory_says_so() {
        let dir = TempDir::new("empty");
        assert_eq!(run("list_dir", &dir.path("")), "(empty directory)");
    }

    #[test]
    fn list_dir_keeps_the_first_200_of_250() {
        let dir = TempDir::new("many");
        // Created in reverse, so the directory's own order is not the sorted one.
        for i in (0..250).rev() {
            fs::write(dir.path(&format!("f{i:03}")), "").unwrap();
        }
        let out = run("list_dir", &dir.path(""));
        let lines: Vec<_> = out.lines().collect();
        assert_eq!(lines.len(), 201);
        let expected: Vec<_> = (0..200).map(|i| format!("f{i:03}")).collect();
        assert_eq!(lines[..200], expected);
        assert_eq!(lines[200], "[truncated: 50 more entries]");
    }
}
