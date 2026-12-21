use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

use tempfile::TempDir;

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("canonical repo root")
}

#[cfg(unix)]
struct RestoreWritable(PathBuf);

#[cfg(unix)]
impl Drop for RestoreWritable {
    fn drop(&mut self) {
        let _ = set_tree_writable(&self.0);
    }
}

#[cfg(unix)]
fn set_tree_readonly(root: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;

    for entry in fs::read_dir(root)? {
        let entry = entry?;
        let path = entry.path();
        if entry.file_type()?.is_dir() {
            set_tree_readonly(&path)?;
        } else {
            fs::set_permissions(&path, fs::Permissions::from_mode(0o444))?;
        }
    }
    fs::set_permissions(root, fs::Permissions::from_mode(0o555))
}

#[cfg(unix)]
fn set_tree_writable(root: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;

    if !root.exists() {
        return Ok(());
    }
    if root.is_dir() {
        fs::set_permissions(root, fs::Permissions::from_mode(0o755))?;
        for entry in fs::read_dir(root)? {
            let entry = entry?;
            let path = entry.path();
            if entry.file_type()?.is_dir() {
                set_tree_writable(&path)?;
            } else {
                fs::set_permissions(&path, fs::Permissions::from_mode(0o644))?;
            }
        }
    } else {
        fs::set_permissions(root, fs::Permissions::from_mode(0o644))?;
    }
    Ok(())
}

#[cfg(any(target_os = "macos", windows))]
fn copy_dir_recursive(src: &Path, dst: &Path) -> std::io::Result<()> {
    fs::create_dir_all(dst)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let from = entry.path();
        let to = dst.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_dir_recursive(&from, &to)?;
        } else {
            fs::copy(&from, &to)?;
        }
    }
    Ok(())
}

#[cfg(any(target_os = "macos", windows))]
fn copy_src_tauri_clean(src: &Path, dst: &Path) -> std::io::Result<()> {
    fs::create_dir_all(dst)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let name = entry.file_name();
        if name == "icons" || name == "gen" {
            continue;
        }
        let from = entry.path();
        let to = dst.join(&name);
        if entry.file_type()?.is_dir() {
            copy_src_tauri_clean(&from, &to)?;
        } else {
            fs::copy(&from, &to)?;
        }
    }
    Ok(())
}

#[cfg(any(target_os = "macos", windows))]
fn snapshot_tree(root: &Path) -> Vec<(PathBuf, u64)> {
    fn walk(base: &Path, dir: &Path, out: &mut Vec<(PathBuf, u64)>) {
        for entry in fs::read_dir(dir).expect("read dir") {
            let entry = entry.expect("dir entry");
            let path = entry.path();
            let rel = path
                .strip_prefix(base)
                .expect("relative path")
                .to_path_buf();
            let meta = entry.metadata().expect("metadata");
            if meta.is_dir() {
                out.push((rel, 0));
                walk(base, &path, out);
            } else {
                out.push((rel, meta.len()));
            }
        }
    }
    let mut entries = Vec::new();
    walk(root, root, &mut entries);
    entries.sort();
    entries
}

#[cfg(any(target_os = "macos", windows))]
fn link_workspace_dir(src: &Path, dst: &Path) {
    #[cfg(unix)]
    std::os::unix::fs::symlink(src, dst).expect("symlink workspace dir");
    #[cfg(windows)]
    {
        let status = Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(dst)
            .arg(src)
            .status()
            .expect("create workspace junction");
        assert!(status.success(), "mklink /J failed for {}", dst.display());
    }
}

#[cfg(any(target_os = "macos", windows))]
fn workspace_target_dir(repo: &Path) -> PathBuf {
    if let Some(dir) = std::env::var_os("CARGO_TARGET_DIR") {
        return PathBuf::from(dir);
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe
            .ancestors()
            .find(|ancestor| ancestor.join("CACHEDIR.TAG").is_file())
        {
            return dir.to_path_buf();
        }
    }
    repo.join("target")
}

#[cfg(any(target_os = "macos", windows))]
#[test]
fn polyclave_app_builds_without_writing_to_crate_dir() {
    let repo = repo_root();
    let scratch = TempDir::new().expect("tempdir");
    let ws = scratch.path();

    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(repo.join("Cargo.toml"), ws.join("Cargo.toml"))
            .expect("symlink Cargo.toml");
        std::os::unix::fs::symlink(repo.join("Cargo.lock"), ws.join("Cargo.lock"))
            .expect("symlink Cargo.lock");
    }
    #[cfg(windows)]
    {
        fs::copy(repo.join("Cargo.toml"), ws.join("Cargo.toml")).expect("copy Cargo.toml");
        fs::copy(repo.join("Cargo.lock"), ws.join("Cargo.lock")).expect("copy Cargo.lock");
    }

    for dir in ["crates", "bins", "tests"] {
        link_workspace_dir(&repo.join(dir), &ws.join(dir));
    }
    let app_dir = ws.join("apps/polyclave-app");
    fs::create_dir_all(&app_dir).expect("create app dir");
    copy_dir_recursive(
        &repo.join("apps/polyclave-app/ui-shell"),
        &app_dir.join("ui-shell"),
    )
    .expect("copy ui-shell");

    let src_tauri = app_dir.join("src-tauri");
    copy_src_tauri_clean(&repo.join("apps/polyclave-app/src-tauri"), &src_tauri)
        .expect("copy src-tauri");
    let before = snapshot_tree(&src_tauri);

    #[cfg(unix)]
    let _guard = {
        set_tree_readonly(&src_tauri).expect("mark src-tauri read-only");
        RestoreWritable(src_tauri.clone())
    };

    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let output = Command::new(cargo)
        .args(["check", "--locked", "--offline", "--manifest-path"])
        .arg(ws.join("Cargo.toml"))
        .args(["-p", "polyclave-app"])
        .env("CARGO_TARGET_DIR", workspace_target_dir(&repo))
        .env_remove("TAURI_CONFIG")
        .output()
        .expect("run cargo check -p polyclave-app");

    assert!(
        output.status.success(),
        "cargo check -p polyclave-app failed with read-only src-tauri:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        !src_tauri.join("icons").exists(),
        "build must not create icons/ inside src-tauri"
    );
    assert!(
        !src_tauri.join("gen").exists(),
        "build must not create gen/ inside src-tauri"
    );
    assert_eq!(
        snapshot_tree(&src_tauri),
        before,
        "build must not create or modify any file inside src-tauri"
    );
}

#[cfg(unix)]
fn git_ok(repo: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .args(args)
        .current_dir(repo)
        .env("GIT_AUTHOR_NAME", "Polyclave Test")
        .env("GIT_AUTHOR_EMAIL", "test@users.noreply.github.com")
        .env("GIT_COMMITTER_NAME", "Polyclave Test")
        .env("GIT_COMMITTER_EMAIL", "test@users.noreply.github.com")
        .output()
        .expect("run git");
    assert!(
        output.status.success(),
        "git {:?} failed: {}",
        args,
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).expect("utf-8 git output")
}

#[cfg(unix)]
fn init_privacy_fixture(root: &Path, second_file: (&str, &str)) -> (PathBuf, String, String) {
    let repo = root.join("repo");
    fs::create_dir_all(&repo).expect("create repo dir");
    git_ok(&repo, &["init", "-b", "main"]);
    fs::write(repo.join("README.md"), "base\n").expect("write README");
    git_ok(&repo, &["add", "README.md"]);
    git_ok(&repo, &["commit", "-m", "base"]);
    let base = git_ok(&repo, &["rev-parse", "HEAD"]).trim().to_owned();

    fs::write(repo.join(second_file.0), second_file.1).expect("write second file");
    git_ok(&repo, &["add", second_file.0]);
    git_ok(&repo, &["commit", "-m", "change"]);
    let head = git_ok(&repo, &["rev-parse", "HEAD"]).trim().to_owned();

    (repo, base, head)
}

#[cfg(unix)]
#[test]
fn privacy_scan_succeeds_with_unwritable_tmpdir() {
    use std::os::unix::fs::PermissionsExt;

    let scratch = TempDir::new().expect("tempdir");
    let unwritable_tmp = scratch.path().join("no-write-tmp");
    fs::create_dir_all(&unwritable_tmp).expect("create unwritable tmp");
    fs::set_permissions(&unwritable_tmp, fs::Permissions::from_mode(0o555))
        .expect("chmod unwritable tmp");
    let _guard = RestoreWritable(unwritable_tmp.clone());

    let (repo, base, head) = init_privacy_fixture(scratch.path(), ("notes.txt", "clean change\n"));
    let root = repo_root();
    let script = root.join("scripts/privacy-scan.sh");
    let py_script = root.join("scripts/privacy_scan.py");
    assert!(
        py_script.is_file(),
        "privacy scan Python must live in scripts/privacy_scan.py"
    );
    let shell_source = fs::read_to_string(&script).expect("read privacy-scan.sh");
    assert!(
        !shell_source.contains("<<"),
        "scripts/privacy-scan.sh must not use a here-document"
    );
    let output = Command::new(&script)
        .arg(&base)
        .current_dir(&repo)
        .env("TMPDIR", &unwritable_tmp)
        .output()
        .expect("run privacy-scan.sh");

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(
        output.status.code(),
        Some(0),
        "expected clean exit 0 with unwritable TMPDIR; stdout={stdout:?} stderr={stderr:?}"
    );
    assert_eq!(
        stdout,
        format!("privacy-scan: clean ({}..{})\n", &base[..12], &head[..12])
    );
    assert!(stderr.is_empty(), "unexpected stderr: {stderr:?}");
}

#[cfg(unix)]
#[test]
fn privacy_scan_reports_known_dirty_fixture_with_unwritable_tmpdir() {
    use std::os::unix::fs::PermissionsExt;

    let scratch = TempDir::new().expect("tempdir");
    let unwritable_tmp = scratch.path().join("no-write-tmp");
    fs::create_dir_all(&unwritable_tmp).expect("create unwritable tmp");
    fs::set_permissions(&unwritable_tmp, fs::Permissions::from_mode(0o555))
        .expect("chmod unwritable tmp");
    let _guard = RestoreWritable(unwritable_tmp.clone());

    let leak_line = ["/", "Users", "/fixture/secret.txt\n"].concat();
    let (repo, base, _head) = init_privacy_fixture(scratch.path(), ("leak.txt", &leak_line));
    let root = repo_root();
    let script = root.join("scripts/privacy-scan.sh");
    let output = Command::new(&script)
        .arg(&base)
        .current_dir(&repo)
        .env("TMPDIR", &unwritable_tmp)
        .output()
        .expect("run privacy-scan.sh");

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(
        output.status.code(),
        Some(1),
        "expected privacy finding exit 1; stdout={stdout:?} stderr={stderr:?}"
    );
    assert!(stdout.is_empty(), "unexpected stdout: {stdout:?}");
    assert!(
        stderr.contains("private path or secret"),
        "expected private path finding in stderr, got: {stderr:?}"
    );
    assert!(
        !stderr.contains(leak_line.trim()),
        "privacy scan must never echo the leaked match: {stderr:?}"
    );

    let py_output = Command::new("python3")
        .args(["-I", "-S"])
        .arg(root.join("scripts/privacy_scan.py"))
        .arg(&base)
        .current_dir(&repo)
        .env("TMPDIR", &unwritable_tmp)
        .output()
        .expect("run privacy_scan.py");
    assert_eq!(py_output.status.code(), Some(1));
    assert_eq!(
        String::from_utf8_lossy(&py_output.stderr),
        stderr,
        "privacy-scan.sh and privacy_scan.py must report the same finding"
    );
}

#[cfg(unix)]
#[test]
fn privacy_scan_accepts_explicit_full_head_and_rejects_invalid_head_args() {
    use std::io::Write;
    use std::os::unix::fs::PermissionsExt;
    use std::process::Stdio;

    let scratch = TempDir::new().expect("tempdir");
    let unwritable_tmp = scratch.path().join("no-write-tmp");
    fs::create_dir_all(&unwritable_tmp).expect("create unwritable tmp");
    fs::set_permissions(&unwritable_tmp, fs::Permissions::from_mode(0o555))
        .expect("chmod unwritable tmp");
    let _guard = RestoreWritable(unwritable_tmp.clone());

    let (repo, base, clean_head) =
        init_privacy_fixture(scratch.path(), ("notes.txt", "clean branch change\n"));
    git_ok(&repo, &["branch", "lead/clean", &clean_head]);

    // Move HEAD to a separate dirty branch so HEAD != explicit head argument.
    let leak_line = ["/", "Users", "/fixture/head-secret.txt\n"].concat();
    git_ok(&repo, &["checkout", "-b", "lead/dirty", &base]);
    fs::write(repo.join("leak.txt"), &leak_line).expect("write dirty file");
    git_ok(&repo, &["add", "leak.txt"]);
    git_ok(&repo, &["commit", "-m", "dirty"]);
    let dirty_head = git_ok(&repo, &["rev-parse", "HEAD"]).trim().to_owned();

    let root = repo_root();
    let py_script = root.join("scripts/privacy_scan.py");
    let py_bytes = fs::read(&py_script).expect("read privacy_scan.py");

    // Clean explicit full head passes even while HEAD points to dirty commit.
    let clean_out = Command::new("python3")
        .args(["-I", "-S", "-B"])
        .arg(&py_script)
        .args([&base, &clean_head])
        .current_dir(&repo)
        .env("TMPDIR", &unwritable_tmp)
        .env("GIT_NO_REPLACE_OBJECTS", "1")
        .env("GIT_NO_LAZY_FETCH", "1")
        .output()
        .expect("run privacy_scan.py with explicit clean head");
    assert_eq!(clean_out.status.code(), Some(0));
    assert_eq!(
        String::from_utf8_lossy(&clean_out.stdout),
        format!(
            "privacy-scan: clean ({}..{})\n",
            &base[..12],
            &clean_head[..12]
        )
    );
    assert!(clean_out.stderr.is_empty());

    // Running from stdin matches file invocation identically.
    let mut child = Command::new("python3")
        .args(["-I", "-S", "-B", "-", &base, &dirty_head])
        .current_dir(&repo)
        .env("TMPDIR", &unwritable_tmp)
        .env("GIT_NO_REPLACE_OBJECTS", "1")
        .env("GIT_NO_LAZY_FETCH", "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn privacy_scan.py from stdin");
    child
        .stdin
        .take()
        .expect("stdin")
        .write_all(&py_bytes)
        .expect("write script");
    let dirty_out = child.wait_with_output().expect("wait for stdin scan");
    assert_eq!(dirty_out.status.code(), Some(1));
    assert!(dirty_out.stdout.is_empty());
    let dirty_stderr = String::from_utf8_lossy(&dirty_out.stderr);
    assert!(dirty_stderr.contains("private path or secret"));
    assert!(!dirty_stderr.contains(leak_line.trim()));

    // Default single-arg CLI still scans base..HEAD (currently dirty_head).
    let cli_out = Command::new(root.join("scripts/privacy-scan.sh"))
        .arg(&base)
        .current_dir(&repo)
        .env("TMPDIR", &unwritable_tmp)
        .output()
        .expect("run privacy-scan.sh single-arg");
    assert_eq!(cli_out.status.code(), Some(1));
    assert_eq!(String::from_utf8_lossy(&cli_out.stderr), dirty_stderr);

    // Invalid second arguments (symbolic, short, uppercase, trailing newline, missing commit, extra arg) fail closed with exit 2.
    let upper = clean_head.to_ascii_uppercase();
    let newline_sha = format!("{clean_head}\n");
    let missing_sha = "0".repeat(40);
    for args in [
        vec![base.as_str(), "HEAD"],
        vec![base.as_str(), "lead/clean"],
        vec![base.as_str(), &clean_head[..12]],
        vec![base.as_str(), upper.as_str()],
        vec![base.as_str(), newline_sha.as_str()],
        vec![base.as_str(), missing_sha.as_str()],
        vec![base.as_str(), clean_head.as_str(), clean_head.as_str()],
    ] {
        let out = Command::new("python3")
            .args(["-I", "-S", "-B"])
            .arg(&py_script)
            .args(&args)
            .current_dir(&repo)
            .env("TMPDIR", &unwritable_tmp)
            .env("GIT_NO_REPLACE_OBJECTS", "1")
            .env("GIT_NO_LAZY_FETCH", "1")
            .output()
            .expect("run privacy_scan.py invalid head");
        assert_eq!(
            out.status.code(),
            Some(2),
            "expected exit 2 for args {args:?}, stdout={:?} stderr={:?}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(out.stdout.is_empty());
        assert!(String::from_utf8_lossy(&out.stderr).contains("incomplete"));
    }
}
