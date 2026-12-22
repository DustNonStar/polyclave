use polyclave_store::DeletedProject;
use std::{
    fs, io,
    path::{Component, Path, PathBuf},
};

fn remove_under(root: &Path, path: &Path) -> io::Result<()> {
    let relative = path
        .strip_prefix(root)
        .map_err(|_| io::Error::other("path is outside state root"))?;
    if relative.as_os_str().is_empty()
        || relative
            .components()
            .any(|part| !matches!(part, Component::Normal(_)))
    {
        return Err(io::Error::other("invalid cleanup path"));
    }
    let mut current = root.to_path_buf();
    let components: Vec<_> = relative.components().collect();
    for (index, part) in components.iter().enumerate() {
        current.push(part.as_os_str());
        let metadata = match fs::symlink_metadata(&current) {
            Ok(metadata) => metadata,
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(err) => return Err(err),
        };
        if index + 1 != components.len() {
            if !metadata.file_type().is_dir() {
                return Err(io::Error::other("unsafe cleanup parent"));
            }
        } else if metadata.file_type().is_dir() {
            fs::remove_dir_all(&current)?;
        } else {
            fs::remove_file(&current)?;
        }
    }
    Ok(())
}

fn attempt_entry(name: &str, id: &str, suffix: &str) -> bool {
    let Some(attempt) = name
        .strip_suffix(suffix)
        .and_then(|s| s.strip_prefix(id))
        .and_then(|s| s.strip_prefix("-a"))
    else {
        return false;
    };
    !attempt.is_empty() && attempt.bytes().all(|c| c.is_ascii_digit())
}

fn single_name(name: &str) -> bool {
    if name.is_empty() || name.contains('\0') || (cfg!(windows) && name.contains(':')) {
        return false;
    }
    let mut components = Path::new(name).components();
    matches!(components.next(), Some(Component::Normal(_))) && components.next().is_none()
}

pub(super) fn cleanup(state: &Path, mirror: &Path, deleted: &DeletedProject) -> Vec<String> {
    let root = match polyclave_os::canonical_real_path(state) {
        Ok(root) => root,
        Err(err) => {
            let message = format!("state root: {err}");
            eprintln!("project cleanup: {message}");
            return vec![message];
        }
    };
    // Replace only the root prefix; never resolve symlinks below the root.
    let normalize = |path: &Path| {
        path.strip_prefix(state)
            .map(|relative| root.join(relative))
            .unwrap_or_else(|_| path.to_path_buf())
    };
    let mut paths = vec![normalize(mirror)];
    let mut errors = Vec::new();
    for path in &deleted.worktree_paths {
        let original = PathBuf::from(path);
        let path = normalize(&original);
        let valid = path.parent() == Some(root.join("worktrees").as_path())
            && path
                .file_name()
                .and_then(|s| s.to_str())
                .is_some_and(|name| deleted.run_ids.iter().any(|id| attempt_entry(name, id, "")));
        if valid {
            // Claude groups its per-worktree session files by an encoded cwd:
            // every non-ASCII-alphanumeric scalar becomes '-'. The earlier
            // encoding kept ':' and other punctuation; on Windows its drive
            // prefix (and colon) would not name a safe child of the projects
            // directory, so add that name only when it is one ordinary
            // component.
            let projects = root.join("isolated-homes/claude/projects");
            let original_text = original.to_string_lossy();
            let current: String = original_text
                .chars()
                .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
                .collect();
            let legacy = original_text.replace(['/', '\\', '.'], "-");
            if single_name(&current) {
                paths.push(projects.join(&current));
            }
            if legacy != current && single_name(&legacy) {
                paths.push(projects.join(&legacy));
            }
            paths.push(path);
        } else {
            errors.push(format!("{}: unsafe worktree path", path.display()));
        }
    }
    for (directory, suffix) in [("staging", ".git"), ("commit-stage", "")] {
        let parent = root.join(directory);
        match fs::symlink_metadata(&parent) {
            Err(err) if err.kind() == io::ErrorKind::NotFound => continue,
            Ok(meta) if meta.file_type().is_dir() => {}
            Ok(_) => {
                errors.push(format!("{directory}: unsafe directory"));
                continue;
            }
            Err(err) => {
                errors.push(format!("{directory}: {err}"));
                continue;
            }
        }
        match fs::read_dir(&parent) {
            Ok(entries) => {
                for entry in entries {
                    match entry {
                        Ok(entry) => {
                            if let Some(name) = entry.file_name().to_str() {
                                if deleted
                                    .run_ids
                                    .iter()
                                    .any(|id| attempt_entry(name, id, suffix))
                                {
                                    paths.push(entry.path());
                                }
                            }
                        }
                        Err(err) => errors.push(format!("{directory}: {err}")),
                    }
                }
            }
            Err(err) => errors.push(format!("{directory}: {err}")),
        }
    }
    for path in paths {
        if let Err(err) = remove_under(&root, &path) {
            let message = format!("{}: {err}", path.display());
            errors.push(message);
        }
    }
    for error in &errors {
        eprintln!("project cleanup: {error}");
    }
    errors
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cleanup_only_removes_owned_attempt_entries() {
        let tmp = tempfile::tempdir().unwrap();
        let root = fs::canonicalize(tmp.path()).unwrap();
        for name in [
            "mirrors/a.git",
            "worktrees/r1-a1",
            "worktrees/r2-a1",
            "staging/r1-a1.git",
            "staging/r2-a1.git",
            "commit-stage/r1-a1",
            "hub-homes/claude",
        ] {
            fs::create_dir_all(root.join(name)).unwrap();
        }
        let deleted = DeletedProject {
            run_ids: vec!["r1".into()],
            session_ids: vec![],
            worktree_paths: vec![root.join("worktrees/r1-a1").to_string_lossy().into()],
        };
        assert!(cleanup(&root, &root.join("mirrors/a.git"), &deleted).is_empty());
        for name in [
            "mirrors/a.git",
            "worktrees/r1-a1",
            "staging/r1-a1.git",
            "commit-stage/r1-a1",
        ] {
            assert!(!root.join(name).exists(), "{name}");
        }
        for name in ["worktrees/r2-a1", "staging/r2-a1.git", "hub-homes/claude"] {
            assert!(root.join(name).exists(), "{name}");
        }
    }

    #[test]
    fn cleanup_accepts_a_reclaimed_worktree() {
        let tmp = tempfile::tempdir().unwrap();
        let root = polyclave_os::canonical_real_path(tmp.path()).unwrap();
        fs::create_dir_all(root.join("worktrees")).unwrap();
        let deleted = DeletedProject {
            run_ids: vec!["r1".into()],
            session_ids: vec![],
            worktree_paths: vec![root.join("worktrees/r1-a1").to_string_lossy().into()],
        };
        assert!(cleanup(&root, &root.join("mirrors/a.git"), &deleted).is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn cleanup_accepts_symlinked_state_root() {
        use std::os::unix::fs::symlink;
        let tmp = tempfile::tempdir().unwrap();
        let root = fs::canonicalize(tmp.path()).unwrap();
        let state = root.join("state");
        let alias = root.join("alias");
        fs::create_dir_all(state.join("mirrors/a.git")).unwrap();
        fs::create_dir_all(state.join("worktrees/r1-a1")).unwrap();
        symlink(&state, &alias).unwrap();
        let deleted = DeletedProject {
            run_ids: vec!["r1".into()],
            session_ids: vec![],
            worktree_paths: vec![alias.join("worktrees/r1-a1").to_string_lossy().into()],
        };
        assert!(cleanup(&alias, &alias.join("mirrors/a.git"), &deleted).is_empty());
        assert!(!state.join("mirrors/a.git").exists());
        assert!(!state.join("worktrees/r1-a1").exists());
    }

    #[cfg(unix)]
    #[test]
    fn cleanup_does_not_follow_symlinked_parent_or_remove_outside_worktree() {
        use std::os::unix::fs::symlink;
        let tmp = tempfile::tempdir().unwrap();
        let root = fs::canonicalize(tmp.path()).unwrap();
        fs::create_dir_all(root.join("outside/r1-a1")).unwrap();
        symlink(root.join("outside"), root.join("worktrees")).unwrap();
        let deleted = DeletedProject {
            run_ids: vec!["r1".into()],
            session_ids: vec![],
            worktree_paths: vec![root.join("worktrees/r1-a1").to_string_lossy().into()],
        };
        assert!(!cleanup(&root, &root.join("mirrors/missing.git"), &deleted).is_empty());
        assert!(root.join("outside/r1-a1").exists());
    }
}
