//! Runs the baseline version of changed tests against a candidate (D28 §7).
//!
//! A change that weakens a test together with the product code it covers still
//! passes its own tests. Putting the old test files on top of the candidate
//! shows what the old tests would have said. A failure is evidence for the
//! Reviewer, not a verdict: the requirement may really have changed.
use crate::{mirror::validate_oid, scope::is_literal_path, GitError};
use polyclave_os::{
    augmented_path_env, cancellable_output, canonical_real_path, create_private_dir,
    resolve_cli_binary,
};
use serde::{Deserialize, Serialize};
use std::{
    cell::Cell,
    ffi::OsStr,
    fs::{self, File},
    io::{self, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
    time::{Duration, Instant},
};

/// Kept from the end of each output stream.
const OUTPUT_TAIL_BYTES: u64 = 8 * 1024;
const RATIONALE_BYTES: usize = 8 * 1024;

/// The existing tests that a commit range changed.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub struct OldTestChanges {
    /// Standalone test files whose baseline version can replace the candidate's.
    /// Empty when the range changed no product file.
    pub overlaid_candidates: Vec<String>,
    /// Existing tests that need a manual comparison because no baseline file can
    /// be put in their place: product files with inline tests, and submodules.
    pub manual_review_files: Vec<String>,
}

/// The project's test command. It runs at the root of the combined tree. A
/// relative `program` with a separator is looked up in that tree.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct OldTestCommand {
    pub program: String,
    pub args: Vec<String>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OldTestRerunStatus {
    /// Nothing to overlay, so no command ran. `manual_review_files` may still
    /// name tests that nobody has compared.
    NotNeeded,
    /// The command succeeded. This does not prove that it ran every overlaid file.
    Passed,
    Failed,
    CompileError,
    TimedOut,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct OldTestRerunReport {
    pub status: OldTestRerunStatus,
    /// The files that had their baseline content in the combined tree.
    pub overlaid_files: Vec<String>,
    /// Never covered by this rerun, whatever `status` says.
    pub manual_review_files: Vec<String>,
    /// The start of the range's commit messages, newest first.
    pub commit_rationale: String,
    /// `None` when no command ran, or when it timed out or died from a signal.
    pub exit_code: Option<i32>,
    /// The end of stdout, then the end of stderr.
    pub output_tail: String,
}

struct Change {
    path: String,
    old_mode: String,
    status: u8,
}

impl Change {
    fn existed(&self) -> bool {
        self.status != b'A'
    }

    /// The base commit has this path as a file or a link, not as a submodule.
    fn has_base_blob(&self) -> bool {
        self.existed() && self.old_mode != "160000"
    }
}

/// Classify the existing tests that `base_sha..head_sha` modified or deleted.
pub fn detect_old_test_changes(
    repo_dir: &Path,
    base_sha: &str,
    head_sha: &str,
) -> Result<OldTestChanges, GitError> {
    Ok(Repo::open(repo_dir, base_sha, head_sha)?.detect()?.0)
}

/// Run `command` on `head_sha` with the changed standalone tests put back to
/// their `base_sha` content.
///
/// The combined tree is a separate temporary repository that only borrows the
/// objects of `repo_dir`, so Git commands of the tests do not see the refs,
/// config or worktree list of `repo_dir`. This is not a sandbox: the command
/// runs candidate code with the permissions and environment of the host.
/// `timeout` limits the command, whose whole process tree is then stopped.
///
/// `Err` means the rerun gave no answer, for example because the program is missing.
pub fn run_old_tests_against_candidate(
    repo_dir: &Path,
    base_sha: &str,
    head_sha: &str,
    command: &OldTestCommand,
    timeout: Duration,
) -> Result<OldTestRerunReport, GitError> {
    run_prepared_old_tests(repo_dir, base_sha, head_sha, timeout, |tree| {
        let mut cmd = Command::new(resolve_program(&command.program, tree)?);
        remove_git_env(&mut cmd);
        cmd.args(&command.args)
            .current_dir(tree)
            .env("PATH", augmented_path_env());
        Ok((cmd, ()))
    })
}

/// [`run_old_tests_against_candidate`] for a caller that isolates the command
/// itself. `prepare` gets the root of the combined tree and is not called when
/// there is nothing to overlay. Its second value is kept until the command ended.
pub fn run_prepared_old_tests<G>(
    repo_dir: &Path,
    base_sha: &str,
    head_sha: &str,
    timeout: Duration,
    prepare: impl FnOnce(&Path) -> Result<(Command, G), GitError>,
) -> Result<OldTestRerunReport, GitError> {
    let repo = Repo::open(repo_dir, base_sha, head_sha)?;
    let (changes, overlay) = repo.detect()?;
    let mut report = OldTestRerunReport {
        status: OldTestRerunStatus::NotNeeded,
        overlaid_files: changes.overlaid_candidates,
        manual_review_files: changes.manual_review_files,
        commit_rationale: repo.commit_rationale()?,
        exit_code: None,
        output_tail: String::new(),
    };
    if overlay.is_empty() {
        return Ok(report);
    }

    let scratch = Scratch::create()?;
    let scratch_dir = canonical_real_path(&scratch.0)?;
    let tree = scratch_dir.join("wt");
    repo.checkout_head(&tree)?;
    for change in &overlay {
        overlay_file(&tree, change, &repo.show(base_sha, &change.path)?)?;
    }

    let (mut cmd, _guard) = prepare(&tree)?;
    // Color codes would hide the compile error markers.
    cmd.env("CARGO_TERM_COLOR", "never");
    let started = Instant::now();
    let timed_out = Cell::new(false);
    let result = cancellable_output(cmd, &scratch_dir, || {
        if started.elapsed() < timeout {
            return Ok(());
        }
        timed_out.set(true);
        Err(io::Error::new(io::ErrorKind::TimedOut, "old test rerun"))
    });
    match result {
        Ok(output) => {
            report.exit_code = output.status.code();
            report.status = if output.status.success() {
                OldTestRerunStatus::Passed
            } else if is_compile_error(&output) {
                OldTestRerunStatus::CompileError
            } else {
                OldTestRerunStatus::Failed
            };
        }
        Err(error) if timed_out.get() && !polyclave_os::is_stop_unconfirmed(&error) => {
            report.status = OldTestRerunStatus::TimedOut;
        }
        Err(error) => return Err(error.into()),
    }
    // `cancellable_output` leaves both streams here, also after a timeout.
    let tails = [
        read_tail(&scratch_dir.join("command.stdout"))?,
        read_tail(&scratch_dir.join("command.stderr"))?,
    ];
    report.output_tail = tails
        .iter()
        .map(|tail| tail.trim())
        .filter(|tail| !tail.is_empty())
        .collect::<Vec<_>>()
        .join("\n");
    Ok(report)
}

struct Repo<'a> {
    git: PathBuf,
    dir: PathBuf,
    base: &'a str,
    head: &'a str,
}

impl<'a> Repo<'a> {
    fn open(dir: &Path, base: &'a str, head: &'a str) -> Result<Self, GitError> {
        validate_oid(base)?;
        validate_oid(head)?;
        let repo = Self {
            git: resolve_cli_binary(Path::new("git"))?,
            dir: canonical_real_path(dir)?,
            base,
            head,
        };
        for sha in [base, head] {
            let commit = format!("{sha}^{{commit}}");
            let found = repo.git(
                &repo.dir,
                &["rev-parse", "--verify", &commit],
                "find commit",
            )?;
            if String::from_utf8_lossy(&found).trim() != sha {
                return Err(GitError::Invalid("range end is not a commit"));
            }
        }
        Ok(repo)
    }

    fn git(&self, dir: &Path, args: &[&str], action: &'static str) -> Result<Vec<u8>, GitError> {
        let mut cmd = Command::new(&self.git);
        remove_git_env(&mut cmd);
        let output = cmd
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "")
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_ALLOW_PROTOCOL", "file")
            .env("GIT_NO_LAZY_FETCH", "1")
            .env("GIT_NO_REPLACE_OBJECTS", "1")
            .env("LC_ALL", "C")
            .stdin(Stdio::null())
            .arg("-C")
            .arg(dir)
            .args(["-c", "core.longpaths=true"])
            .args(args)
            .output()?;
        if !output.status.success() {
            return Err(GitError::Command(action));
        }
        Ok(output.stdout)
    }

    /// The classification, and the changes behind `overlaid_candidates`.
    fn detect(&self) -> Result<(OldTestChanges, Vec<Change>), GitError> {
        let mut manual_review_files = Vec::new();
        let mut overlay = Vec::new();
        let mut product_changed = false;
        for change in self.changed_files()? {
            if is_standalone_test(&change.path) {
                if change.has_base_blob() {
                    overlay.push(change);
                } else if change.existed() {
                    manual_review_files.push(change.path);
                }
            } else if !is_documentation(&change.path) {
                product_changed = true;
                if self.has_inline_tests(&change)? {
                    manual_review_files.push(change.path);
                }
            }
        }
        if !product_changed {
            overlay.clear();
        }
        let changes = OldTestChanges {
            overlaid_candidates: overlay.iter().map(|c| c.path.clone()).collect(),
            manual_review_files,
        };
        Ok((changes, overlay))
    }

    fn changed_files(&self) -> Result<Vec<Change>, GitError> {
        // Like `--name-status`, plus the file modes. Without renames, a moved
        // test is a deletion that the overlay puts back.
        let raw = self.git(
            &self.dir,
            &[
                "diff",
                "--no-ext-diff",
                "--no-textconv",
                "--no-renames",
                "--no-relative",
                "--ignore-submodules=none",
                "--raw",
                "-z",
                &format!("{}..{}", self.base, self.head),
                "--",
            ],
            "diff old tests",
        )?;
        parse_raw_diff(&raw)
    }

    fn has_inline_tests(&self, change: &Change) -> Result<bool, GitError> {
        if !change.has_base_blob() || !(is_rust(&change.path) || is_script(&change.path)) {
            return Ok(false);
        }
        if has_inline_test_marker(&change.path, &self.show(self.base, &change.path)?) {
            return Ok(true);
        }
        Ok(change.status == b'M'
            && has_inline_test_marker(&change.path, &self.show(self.head, &change.path)?))
    }

    fn show(&self, sha: &str, path: &str) -> Result<Vec<u8>, GitError> {
        self.git(
            &self.dir,
            &["show", "--no-textconv", &format!("{sha}:{path}")],
            "read file from commit",
        )
    }

    fn commit_rationale(&self) -> Result<String, GitError> {
        let log = self.git(
            &self.dir,
            &[
                "log",
                "--no-show-signature",
                "--no-color",
                "--encoding=UTF-8",
                "--format=%B",
                &format!("{}..{}", self.base, self.head),
                "--",
            ],
            "read commit messages",
        )?;
        let text = String::from_utf8_lossy(&log);
        let text = text.trim();
        if text.len() <= RATIONALE_BYTES {
            return Ok(text.to_owned());
        }
        let cut = text.floor_char_boundary(RATIONALE_BYTES);
        Ok(format!("{}\n[commit messages truncated]", &text[..cut]))
    }

    /// Check out the candidate in a new repository that borrows our objects.
    fn checkout_head(&self, tree: &Path) -> Result<(), GitError> {
        let objects = self.git(
            &self.dir,
            &[
                "rev-parse",
                "--path-format=absolute",
                "--git-path",
                "objects",
            ],
            "find the object directory",
        )?;
        let objects = objects.trim_ascii_end();
        if objects.contains(&b'\n') {
            return Err(GitError::Invalid("object directory has a line break"));
        }
        create_private_dir(tree)?;
        // An empty template keeps the user's hooks out.
        self.git(
            tree,
            &["init", "--quiet", "--template="],
            "create the old test tree",
        )?;
        let info = tree.join(".git").join("objects").join("info");
        fs::create_dir_all(&info)?;
        fs::write(info.join("alternates"), [objects, b"\n"].concat())?;
        self.git(
            tree,
            &["checkout", "--quiet", "--detach", self.head],
            "check out the candidate for old tests",
        )?;
        Ok(())
    }
}

/// Removes the combined tree on every exit.
struct Scratch(PathBuf);

impl Scratch {
    fn create() -> Result<Self, GitError> {
        let name = format!("polyclave-old-tests-{}", uuid::Uuid::new_v4());
        let dir = std::env::temp_dir().join(name);
        create_private_dir(&dir)?;
        Ok(Self(dir))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        #[cfg(windows)]
        clear_readonly_objects(&self.0.join("wt").join(".git").join("objects"));
        let _ = polyclave_os::remove_tree(&self.0, &mut 0);
    }
}

/// Git writes read-only loose objects, which Windows does not delete. This only
/// visits the scratch object store, never the one named in `info/alternates`.
#[cfg(windows)]
#[allow(clippy::permissions_set_readonly_false)]
fn clear_readonly_objects(dir: &Path) {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            continue;
        }
        if meta.is_dir() {
            clear_readonly_objects(&entry.path());
        } else if meta.is_file() && meta.permissions().readonly() {
            let mut permissions = meta.permissions();
            permissions.set_readonly(false);
            let _ = fs::set_permissions(entry.path(), permissions);
        }
    }
}

fn remove_git_env(cmd: &mut Command) {
    for (key, _) in std::env::vars_os() {
        if key
            .to_string_lossy()
            .to_ascii_uppercase()
            .starts_with("GIT_")
        {
            cmd.env_remove(key);
        }
    }
}

fn parse_raw_diff(raw: &[u8]) -> Result<Vec<Change>, GitError> {
    const BAD: &str = "unexpected record in raw diff";
    let raw =
        std::str::from_utf8(raw).map_err(|_| GitError::Invalid("non-Unicode path in diff"))?;
    let mut fields = raw.split_terminator('\0');
    let mut changes = Vec::new();
    // `:<old mode> <new mode> <old id> <new id> <status>`, then the path.
    while let Some(meta) = fields.next() {
        let path = fields.next().ok_or(GitError::Invalid(BAD))?;
        let meta: Vec<_> = meta.split(' ').collect();
        let [old_mode, _, _, _, status] = meta[..] else {
            return Err(GitError::Invalid(BAD));
        };
        let old_mode = old_mode.strip_prefix(':').ok_or(GitError::Invalid(BAD))?;
        let [status @ (b'A' | b'D' | b'M' | b'T')] = *status.as_bytes() else {
            return Err(GitError::Invalid(BAD));
        };
        changes.push(Change {
            path: path.to_owned(),
            old_mode: old_mode.to_owned(),
            status,
        });
    }
    Ok(changes)
}

fn is_standalone_test(path: &str) -> bool {
    let (dir, name) = path.rsplit_once('/').unwrap_or(("", path));
    dir.split('/').any(|part| part == "tests")
        || name.ends_with("_tests.rs")
        || name.ends_with("_test.rs")
        || name.contains(".test.")
        || name.contains(".spec.")
}

/// Everything else counts as product code, because an extra rerun is cheaper
/// than a missed one.
fn is_documentation(path: &str) -> bool {
    matches!(extension(path), "md" | "markdown" | "rst" | "adoc")
}

fn extension(path: &str) -> &str {
    let extension = Path::new(path).extension();
    extension.and_then(OsStr::to_str).unwrap_or("")
}

fn is_rust(path: &str) -> bool {
    extension(path) == "rs"
}

fn is_script(path: &str) -> bool {
    matches!(
        extension(path),
        "js" | "jsx" | "mjs" | "cjs" | "ts" | "tsx" | "mts" | "cts" | "vue" | "svelte"
    )
}

/// A false match only asks for a manual look, so this errs towards matching.
fn has_inline_test_marker(path: &str, content: &[u8]) -> bool {
    let text = String::from_utf8_lossy(content);
    if is_script(path) {
        return text.contains("import.meta.vitest");
    }
    let compact: String = text.chars().filter(|c| !c.is_whitespace()).collect();
    compact.split('#').skip(1).any(|rest| {
        let rest = rest.strip_prefix('!').unwrap_or(rest);
        let Some((attribute, _)) = rest.strip_prefix('[').and_then(|r| r.split_once(']')) else {
            return false;
        };
        if let Some(condition) = attribute.strip_prefix("cfg(") {
            // Also `cfg(all(test, unix))`.
            return condition
                .split(|c: char| !c.is_alphanumeric() && c != '_')
                .any(|word| word == "test");
        }
        // `test`, `tokio::test(flavor = "...")`, `rstest`.
        let name = attribute.split('(').next().unwrap_or("");
        matches!(name.rsplit("::").next(), Some("test" | "rstest"))
    })
}

/// Write one baseline file without following any link of the candidate.
fn overlay_file(tree: &Path, change: &Change, content: &[u8]) -> Result<(), GitError> {
    if !is_literal_path(&change.path) {
        return Err(GitError::Invalid("unsafe path for an old test"));
    }
    let mut target = tree.to_path_buf();
    let mut parts = change.path.split('/').peekable();
    while let Some(part) = parts.next() {
        target.push(part);
        let is_parent = parts.peek().is_some();
        match fs::symlink_metadata(&target) {
            Ok(meta) if meta.is_dir() => {
                if !is_parent {
                    fs::remove_dir_all(&target)?;
                }
                continue;
            }
            Ok(_) => fs::remove_file(&target)?,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
        if is_parent {
            fs::create_dir(&target)?;
        }
    }
    #[cfg(unix)]
    if change.old_mode == "120000" {
        use std::os::unix::ffi::OsStrExt;
        std::os::unix::fs::symlink(OsStr::from_bytes(content), &target)?;
        return Ok(());
    }
    // Elsewhere a link becomes a file with its target, like `core.symlinks=false`.
    let mut file = File::create_new(&target)?;
    file.write_all(content)?;
    #[cfg(unix)]
    if change.old_mode == "100755" {
        use std::os::unix::fs::PermissionsExt;
        file.set_permissions(fs::Permissions::from_mode(0o755))?;
    }
    Ok(())
}

fn resolve_program(program: &str, tree: &Path) -> Result<PathBuf, GitError> {
    let path = Path::new(program);
    if path.components().count() > 1 {
        // An absolute program replaces `tree` here.
        return Ok(tree.join(path));
    }
    let resolved = resolve_cli_binary(path)?;
    if !cfg!(windows) {
        // The child's PATH finds it again under the requested name, which
        // rustup proxies depend on and a resolved link can lose.
        return Ok(path.to_path_buf());
    }
    // Windows starts the process without a PATH search, so it needs a full path.
    let same_name = resolved
        .file_stem()
        .zip(path.file_stem())
        .is_some_and(|(found, wanted)| found.eq_ignore_ascii_case(wanted));
    if same_name {
        return Ok(resolved);
    }
    let unresolved = std::env::split_paths(&augmented_path_env())
        .map(|dir| dir.join(path).with_extension("exe"))
        .find(|candidate| candidate.is_file());
    Ok(unresolved.unwrap_or(resolved))
}

fn is_compile_error(output: &Output) -> bool {
    let text = [&output.stdout[..], b"\n", &output.stderr[..]].concat();
    let text = String::from_utf8_lossy(&text);
    // Cargo builds everything first, so a test summary means the build worked
    // and the marker comes from a test's own output.
    !text.lines().any(|line| line.starts_with("test result: "))
        && text.lines().any(|line| {
            line.trim_start().starts_with("error[E") || line.contains("could not compile")
        })
}

fn read_tail(path: &Path) -> io::Result<String> {
    let mut file = match File::open(path) {
        Ok(file) => file,
        // A timeout before the start leaves no output files.
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(String::new()),
        Err(error) => return Err(error),
    };
    let start = file.metadata()?.len().saturating_sub(OUTPUT_TAIL_BYTES);
    file.seek(SeekFrom::Start(start))?;
    let mut bytes = Vec::new();
    file.take(OUTPUT_TAIL_BYTES).read_to_end(&mut bytes)?;
    let text = String::from_utf8_lossy(&bytes);
    Ok(if start > 0 {
        format!("[output truncated]\n{text}")
    } else {
        text.into_owned()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn standalone_tests_are_recognized_by_path() {
        for path in [
            "tests/a.rs",
            "crates/x/tests/fixtures/data.json",
            "ui/tests/gate.mjs",
            "src/scope_tests.rs",
            "src/scope_test.rs",
            "ui/a.test.ts",
            "ui/a.spec.tsx",
        ] {
            assert!(is_standalone_test(path), "{path}");
        }
        for path in ["src/latest.rs", "src/tests.rs", "contests/a.rs", "tests"] {
            assert!(!is_standalone_test(path), "{path}");
        }
    }

    #[test]
    fn inline_markers_are_recognized() {
        for text in [
            "#[cfg(test)]\nmod tests {}",
            "#![cfg(test)]",
            "#[cfg( all(unix, test) )]",
            "#[test]\nfn a() {}",
            "#[tokio::test(flavor = \"multi_thread\")]",
        ] {
            assert!(has_inline_test_marker("a.rs", text.as_bytes()), "{text}");
        }
        for text in ["fn test() {}", "#[cfg(unix)]", "#[derive(Debug)]"] {
            assert!(!has_inline_test_marker("a.rs", text.as_bytes()), "{text}");
        }
        assert!(has_inline_test_marker(
            "a.ts",
            b"if (import.meta.vitest) {}"
        ));
    }

    #[test]
    fn a_missing_output_file_has_an_empty_tail() {
        let dir = Scratch::create().unwrap();
        assert_eq!(read_tail(&dir.0.join("command.stdout")).unwrap(), "");
        // Only a missing file counts as empty.
        assert!(read_tail(&dir.0).is_err());
    }

    #[test]
    fn scratch_with_read_only_git_objects_is_removed() {
        let scratch = Scratch::create().unwrap();
        let root = scratch.0.clone();
        let objects = root.join("wt/.git/objects/ab");
        fs::create_dir_all(&objects).unwrap();
        let object = objects.join("cd");
        fs::write(&object, "x").unwrap();
        let mut permissions = fs::metadata(&object).unwrap().permissions();
        permissions.set_readonly(true);
        fs::set_permissions(&object, permissions).unwrap();
        drop(scratch);
        assert!(!root.exists());
    }

    #[test]
    fn malformed_diff_records_are_refused() {
        for raw in [
            ":100644 100644 a b M\0",
            "100644 100644 a b M\0x\0",
            ":100644 100644 a b R100\0x\0",
        ] {
            assert!(parse_raw_diff(raw.as_bytes()).is_err(), "{raw:?}");
        }
    }
}
