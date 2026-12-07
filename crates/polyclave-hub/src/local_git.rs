use serde_json::{json, Value};
use std::{
    io::Read,
    path::Path,
    process::{Command, Stdio},
};

const LIMIT: usize = 256 * 1024;

fn git(repo: &Path, args: &[&str], limit: usize) -> Result<(Vec<u8>, bool), String> {
    let mut command = Command::new("git");
    for (key, _) in std::env::vars_os() {
        if key
            .to_string_lossy()
            .to_ascii_uppercase()
            .starts_with("GIT_")
        {
            command.env_remove(key);
        }
    }
    let mut child = command
        .arg("--no-optional-locks")
        .args(args)
        .current_dir(repo)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_NO_LAZY_FETCH", "1")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "")
        .env("GIT_NO_REPLACE_OBJECTS", "1")
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| "could not start local git".to_owned())?;
    let mut bytes = Vec::new();
    child
        .stdout
        .take()
        .unwrap()
        .take((limit + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(|_| "could not read local git output".to_owned())?;
    let truncated = bytes.len() > limit;
    if truncated {
        let _ = child.kill();
        bytes.truncate(limit);
    }
    let status = child
        .wait()
        .map_err(|_| "could not wait for local git".to_owned())?;
    if !status.success() && !truncated {
        return Err("local git read failed".into());
    }
    Ok((bytes, truncated))
}

#[derive(Clone)]
struct Ref {
    name: String,
    full: String,
    sha: String,
    time: String,
    head: bool,
}

fn refs(repo: &Path) -> Result<(Vec<Ref>, bool), String> {
    let (bytes, truncated) = git(
        repo,
        &[
            "for-each-ref",
            "--format=%(refname)%00%(objectname)%00%(committerdate:iso-strict)%00%(HEAD)",
            "refs/heads/",
            "refs/remotes/",
            "refs/bases/",
        ],
        1024 * 1024,
    )?;
    let mut out = Vec::new();
    for line in bytes.split(|b| *b == b'\n') {
        let Ok(line) = std::str::from_utf8(line) else {
            continue;
        };
        let parts: Vec<_> = line.split('\0').collect();
        if parts.len() != 4 {
            continue;
        }
        let full = parts[0];
        let name = full
            .strip_prefix("refs/heads/")
            .or_else(|| full.strip_prefix("refs/remotes/"))
            .or_else(|| full.strip_prefix("refs/"));
        if let Some(name) = name {
            out.push(Ref {
                name: name.into(),
                full: full.into(),
                sha: parts[1].into(),
                time: parts[2].into(),
                head: parts[3] == "*",
            });
        }
    }
    Ok((out, truncated))
}

/// Reads only git objects and refs. A missing branch returns None for fallback.
pub fn read(repo: &Path, tool: &str, args: &Value) -> Result<Option<Value>, String> {
    read_inner(repo, tool, args, false)
}

pub fn read_mirror(repo: &Path, tool: &str, args: &Value) -> Result<Option<Value>, String> {
    read_inner(repo, tool, args, true)
}

fn read_inner(
    repo: &Path,
    tool: &str,
    args: &Value,
    mirror: bool,
) -> Result<Option<Value>, String> {
    let (mut refs, refs_truncated) = refs(repo)?;
    refs.retain(|r| {
        if mirror {
            r.full.starts_with("refs/heads/agent/") || r.full.starts_with("refs/bases/")
        } else {
            !r.full.starts_with("refs/bases/")
        }
    });
    if tool == "list_branches" {
        let prefix = args.get("prefix").and_then(Value::as_str).unwrap_or("");
        if prefix.len() > 200 {
            return Err("branch prefix is too long".into());
        }
        let all: Vec<_> = refs.iter().filter(|r| r.name.starts_with(prefix)).collect();
        let clipped = all.iter().any(|r| r.name.len() > 200);
        let branches: Vec<_> = all
            .iter()
            .take(100)
            .map(|r| json!({"name":r.name.chars().take(200).collect::<String>(),"sha":r.sha,"commit_time":r.time,"source":if mirror {"mirror"} else {"local"}}))
            .collect();
        return Ok(Some(
            json!({"source":"local", "branches":branches, "truncated":refs_truncated || clipped || all.len()>100}),
        ));
    }
    let branch = args
        .get("branch")
        .and_then(Value::as_str)
        .ok_or("branch is required")?;
    if branch.len() > 200 || !crate::scm::valid_branch_name(branch) {
        return Err("invalid branch".into());
    }
    let Some(head) = refs.iter().find(|r| r.name == branch || r.full == branch) else {
        if refs_truncated {
            return Err("local refs were truncated before the branch was found".into());
        }
        return Ok(None);
    };
    if tool == "read_branch_file" {
        let path = args
            .get("path")
            .and_then(Value::as_str)
            .ok_or("path is required")?;
        if !crate::repo_tools::safe_repository_path(path)
            || path.chars().any(char::is_control)
            || path.split('/').count() > 32
        {
            return Err("path is outside the allowed repository files".into());
        }
        let object = format!("{}:{path}", head.sha);
        let (bytes, truncated) = git(repo, &["show", &object], LIMIT)?;
        if truncated
            || bytes
                .iter()
                .any(|b| *b < 32 && !matches!(b, b'\n' | b'\r' | b'\t'))
        {
            return Err("file is binary or exceeds the size limit".into());
        }
        let content = String::from_utf8(bytes).map_err(|_| "file is binary or not UTF-8")?;
        crate::repo_tools::check_review_diff(&content)
            .map_err(|_| "file contains private key material")?;
        return Ok(Some(
            json!({"source":"local","commit_time":head.time,"branch":branch,"path":path,"content":content,"truncated":false}),
        ));
    }
    if tool != "branch_commits" {
        return Err("unknown local git tool".into());
    }
    let base = args.get("base").and_then(Value::as_str).unwrap_or_else(|| {
        let run_base = branch
            .strip_prefix("agent/")
            .and_then(|s| s.split('/').next())
            .map(|s| format!("bases/{s}"));
        refs.iter()
            .find(|r| run_base.as_ref().is_some_and(|name| &r.name == name))
            .or_else(|| {
                refs.iter()
                    .find(|r| r.name == "main")
                    .or_else(|| refs.iter().find(|r| r.name == "master"))
                    .or_else(|| refs.iter().find(|r| r.head))
            })
            .map(|r| r.name.as_str())
            .unwrap_or("main")
    });
    if base.len() > 200 || !crate::scm::valid_branch_name(base) {
        return Err("invalid base branch".into());
    }
    let base_ref = refs
        .iter()
        .find(|r| r.name == base || r.full == base)
        .ok_or("base branch not found locally")?;
    let range = format!("{}..{}", base_ref.sha, head.sha);
    let (log, log_truncated) = git(
        repo,
        &[
            "log",
            "--no-show-signature",
            "--format=%H%x00%s%x00%an",
            "-n",
            "101",
            &range,
        ],
        LIMIT,
    )?;
    let mut commits = Vec::new();
    let mut clipped = log_truncated;
    for line in log.split(|b| *b == b'\n') {
        let Ok(line) = std::str::from_utf8(line) else {
            clipped = true;
            continue;
        };
        let p: Vec<_> = line.split('\0').collect();
        if p.len() == 3 {
            if commits.len() == 100 {
                clipped = true;
                break;
            }
            commits.push(json!({"sha":p[0],"subject":p[1].chars().take(400).collect::<String>(),"author":p[2].chars().take(200).collect::<String>()}));
            clipped |= p[1].len() > 400 || p[2].len() > 200;
        }
    }
    let (diff, diff_truncated) = git(
        repo,
        &[
            "diff",
            "--stat",
            "--numstat",
            "--no-ext-diff",
            "--no-renames",
            &base_ref.sha,
            &head.sha,
        ],
        LIMIT,
    )?;
    let mut files = Vec::new();
    for line in String::from_utf8_lossy(&diff).lines() {
        let p: Vec<_> = line.splitn(3, '\t').collect();
        if p.len() == 3 {
            if files.len() == 100 {
                clipped = true;
                break;
            }
            files.push(json!({"path":p[2].chars().take(400).collect::<String>(),"additions":p[0].parse::<u64>().ok(),"deletions":p[1].parse::<u64>().ok()}));
            clipped |= p[2].len() > 400;
        }
    }
    Ok(Some(
        json!({"source":"local","commit_time":head.time,"base":base,"branch":branch,"commits":commits,"files":files,"truncated":clipped || diff_truncated || refs_truncated}),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    #[test]
    fn read_branch_file_refuses_key_marker() {
        let dir = tempfile::tempdir().unwrap();
        let git = |args: &[&str]| {
            assert!(Command::new("git")
                .current_dir(dir.path())
                .args(args)
                .status()
                .unwrap()
                .success());
        };
        git(&["init", "-b", "main", "--template="]);
        git(&["config", "user.name", "Fixture"]);
        git(&["config", "user.email", "fixture@example.invalid"]);
        let marker = ["PRIVATE", " KEY", "-----"].concat();
        std::fs::write(dir.path().join("file"), marker).unwrap();
        git(&["add", "file"]);
        git(&["commit", "-m", "fixture"]);
        let err = read(
            dir.path(),
            "read_branch_file",
            &json!({"branch":"main", "path":"file"}),
        )
        .unwrap_err();
        assert_eq!(err, "file contains private key material");
    }

    #[test]
    fn reads_local_branch_without_remote() {
        let dir = tempfile::tempdir().unwrap();
        let git = |args: &[&str]| {
            let output = Command::new("git")
                .current_dir(dir.path())
                .args(args)
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
        };
        git(&["init", "-b", "main", "--template="]);
        git(&["config", "user.name", "Fixture"]);
        git(&["config", "user.email", "fixture@example.invalid"]);
        std::fs::write(dir.path().join("base"), "base").unwrap();
        git(&["add", "base"]);
        git(&["commit", "-m", "base"]);
        git(&["checkout", "-b", "lead/job"]);
        std::fs::write(dir.path().join("file"), "local content\n").unwrap();
        git(&["add", "file"]);
        git(&["commit", "-m", "change"]);
        let list = read(
            dir.path(),
            "list_branches",
            &serde_json::json!({"prefix":"lead/"}),
        )
        .unwrap()
        .unwrap();
        assert_eq!(list["branches"][0]["name"], "lead/job");
        assert!(list["branches"][0]["commit_time"].is_string());
        let commits = read(
            dir.path(),
            "branch_commits",
            &serde_json::json!({"branch":"lead/job"}),
        )
        .unwrap()
        .unwrap();
        assert_eq!(commits["commits"][0]["subject"], "change");
        assert_eq!(commits["files"][0]["path"], "file");
        let file = read(
            dir.path(),
            "read_branch_file",
            &serde_json::json!({"branch":"lead/job", "path":"file"}),
        )
        .unwrap()
        .unwrap();
        assert_eq!(file["content"], "local content\n");
        assert_eq!(file["source"], "local");
        git(&["update-ref", "refs/remotes/upstream/topic", "HEAD"]);
        let remote = read(
            dir.path(),
            "read_branch_file",
            &serde_json::json!({"branch":"upstream/topic", "path":"file"}),
        )
        .unwrap()
        .unwrap();
        assert_eq!(remote["source"], "local");
        std::fs::write(dir.path().join("binary"), [0, 1, 2]).unwrap();
        std::fs::write(dir.path().join("large"), vec![b'x'; LIMIT + 1]).unwrap();
        git(&["add", "binary", "large"]);
        git(&["commit", "-m", "binary files"]);
        for path in ["binary", "large", "../base"] {
            assert!(read(
                dir.path(),
                "read_branch_file",
                &serde_json::json!({"branch":"lead/job", "path":path})
            )
            .is_err());
        }
        git(&["branch", "agent/run/a1"]);
        git(&["update-ref", "refs/bases/run", "main"]);
        let mirror = read_mirror(
            dir.path(),
            "branch_commits",
            &serde_json::json!({"branch":"agent/run/a1"}),
        )
        .unwrap()
        .unwrap();
        assert_eq!(mirror["base"], "bases/run");
        assert_eq!(mirror["commits"][0]["subject"], "binary files");
        assert!(read_mirror(
            dir.path(),
            "read_branch_file",
            &serde_json::json!({"branch":"refs/bases/run", "path":"base"})
        )
        .unwrap()
        .is_some());
    }
}
