//! Whether a finished Attempt's worktree can be rebuilt from the host mirror.
//!
//! The Worker controls the worktree and its Git configuration, so no command
//! here runs inside it. Git runs in the mirror and reads worktree files as
//! bytes (`--no-filters`). The worktree's index is never consulted, so
//! `assume-unchanged`, `skip-worktree`, ignore rules and filters hide nothing.
//! What cannot be shown to be in the mirror keeps the worktree.

use super::*;
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    ffi::{OsStr, OsString},
    process::Output,
};

/// Why a worktree stays.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kept {
    NotFinished,
    WriterPossible,
    /// No commit to compare with is in the mirror.
    MissingCommit,
    /// The mirror cannot read all of its objects.
    MirrorIncomplete,
    /// Content, file type or executable bit differs.
    Changed,
    MissingFile,
    /// A file that is not in the commit, ignored or not.
    ExtraFile,
    Submodule,
    NestedRepository,
    /// `.git` holds something Git would not have written there.
    GitState,
    /// `.git` stores an object that the mirror does not.
    UnsavedObjects,
    Unreadable,
}

impl Kept {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::NotFinished => "not_finished",
            Self::WriterPossible => "writer_possible",
            Self::MissingCommit => "missing_commit",
            Self::MirrorIncomplete => "mirror_incomplete",
            Self::Changed => "changed",
            Self::MissingFile => "missing_file",
            Self::ExtraFile => "extra_file",
            Self::Submodule => "submodule",
            Self::NestedRepository => "nested_repository",
            Self::GitState => "git_state",
            Self::UnsavedObjects => "unsaved_objects",
            Self::Unreadable => "unreadable",
        }
    }
}

pub(crate) type Proof = std::result::Result<(), Kept>;

fn unreadable<E>(_: E) -> Kept {
    Kept::Unreadable
}

enum Found {
    File { executable: bool },
    Link(Vec<u8>),
}

/// Paths as Git writes them: bytes, with `/` between components.
type Files = BTreeMap<Vec<u8>, Found>;
/// Mode and object ID of each entry of a commit.
type Tree = BTreeMap<Vec<u8>, (u32, String)>;

#[cfg(unix)]
fn bytes_of(name: &OsStr) -> std::result::Result<Vec<u8>, Kept> {
    use std::os::unix::ffi::OsStrExt;
    Ok(name.as_bytes().to_vec())
}

#[cfg(not(unix))]
fn bytes_of(name: &OsStr) -> std::result::Result<Vec<u8>, Kept> {
    name.to_str()
        .map(|n| n.as_bytes().to_vec())
        .ok_or(Kept::Unreadable)
}

#[cfg(unix)]
fn executable(meta: &std::fs::Metadata) -> bool {
    use std::os::unix::fs::PermissionsExt;
    meta.permissions().mode() & 0o100 != 0
}

fn is_oid(text: &str) -> bool {
    matches!(text.len(), 40 | 64) && text.bytes().all(|c| c.is_ascii_hexdigit())
}

/// Every file and link below `root` except its own `.git`, which must be a
/// directory. Links are read and never followed.
fn walk(root: &Path) -> std::result::Result<Files, Kept> {
    let real_dir = |path: &Path| std::fs::symlink_metadata(path).is_ok_and(|m| m.is_dir());
    if !real_dir(root) || !real_dir(&root.join(".git")) {
        return Err(Kept::GitState);
    }
    let mut files = Files::new();
    let mut pending = vec![(root.to_path_buf(), Vec::new())];
    while let Some((dir, prefix)) = pending.pop() {
        for entry in std::fs::read_dir(dir).map_err(unreadable)? {
            let entry = entry.map_err(unreadable)?;
            let mut path = prefix.clone();
            let name = bytes_of(&entry.file_name())?;
            path.extend_from_slice(&name);
            if name.eq_ignore_ascii_case(b".git") {
                if prefix.is_empty() {
                    continue;
                }
                return Err(Kept::NestedRepository);
            }
            let meta = std::fs::symlink_metadata(entry.path()).map_err(unreadable)?;
            if meta.is_dir() {
                path.push(b'/');
                pending.push((entry.path(), path));
            } else if meta.is_symlink() {
                let target = std::fs::read_link(entry.path()).map_err(unreadable)?;
                files.insert(path, Found::Link(bytes_of(target.as_os_str())?));
            } else if meta.is_file() {
                #[cfg(unix)]
                let executable = executable(&meta);
                #[cfg(not(unix))]
                let executable = false;
                files.insert(path, Found::File { executable });
            } else {
                return Err(Kept::ExtraFile);
            }
        }
    }
    Ok(files)
}

fn relative(path: &[u8]) -> std::result::Result<PathBuf, Kept> {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        Ok(PathBuf::from(OsStr::from_bytes(path)))
    }
    #[cfg(not(unix))]
    {
        std::str::from_utf8(path)
            .map(PathBuf::from)
            .map_err(unreadable)
    }
}

/// The object IDs stored in a worktree's `.git`, loose and packed. Only what
/// Git itself writes there may be present.
fn stored_objects(
    git: &dyn Fn(&[&OsStr]) -> std::result::Result<Output, Kept>,
    git_dir: &Path,
) -> std::result::Result<HashSet<String>, Kept> {
    const OWN_FILES: [&str; 7] = [
        "HEAD",
        "config",
        "index",
        "packed-refs",
        "ORIG_HEAD",
        "FETCH_HEAD",
        "COMMIT_EDITMSG",
    ];
    let mut objects = HashSet::new();
    let mut packs: HashMap<String, (bool, Option<PathBuf>)> = HashMap::new();
    let mut pending = vec![(git_dir.to_path_buf(), Vec::<String>::new())];
    while let Some((dir, above)) = pending.pop() {
        for entry in std::fs::read_dir(dir).map_err(unreadable)? {
            let entry = entry.map_err(unreadable)?;
            let name = entry.file_name().into_string().map_err(unreadable)?;
            let kind = entry.file_type().map_err(unreadable)?;
            let mut parts: Vec<&str> = above.iter().map(String::as_str).collect();
            parts.push(&name);
            if kind.is_dir() {
                if above.is_empty() && !matches!(name.as_str(), "refs" | "logs" | "objects") {
                    return Err(Kept::GitState);
                }
                let parts = parts.into_iter().map(str::to_owned).collect();
                pending.push((entry.path(), parts));
                continue;
            }
            if !kind.is_file() {
                return Err(Kept::GitState);
            }
            let text = || std::fs::read_to_string(entry.path()).map_err(|_| Kept::GitState);
            let expected = match parts.as_slice() {
                [own] => OWN_FILES.contains(own),
                ["refs", ..] => {
                    let text = text()?;
                    let text = text.trim_end();
                    is_oid(text) || text.starts_with("ref: refs/")
                }
                ["logs", ..] => text()?.lines().all(|line| {
                    let mut words = line.split(' ');
                    words.next().is_some_and(is_oid) && words.next().is_some_and(is_oid)
                }),
                ["objects", "pack", file] => match file.split_once('.') {
                    Some((stem, "pack")) => {
                        packs.entry(stem.to_owned()).or_default().0 = true;
                        true
                    }
                    Some((stem, "idx")) => {
                        packs.entry(stem.to_owned()).or_default().1 = Some(entry.path());
                        true
                    }
                    Some((_, "rev")) => true,
                    _ => false,
                },
                ["objects", start, rest] if start.len() == 2 => {
                    let oid = format!("{start}{rest}");
                    let valid = is_oid(&oid);
                    objects.insert(oid);
                    valid
                }
                _ => false,
            };
            if !expected {
                return Err(Kept::GitState);
            }
        }
    }
    for pack in packs.into_values() {
        let (true, Some(index)) = pack else {
            return Err(Kept::GitState);
        };
        let listed = git(&["verify-pack".as_ref(), "-v".as_ref(), index.as_os_str()])?;
        if !listed.status.success() {
            return Err(Kept::Unreadable);
        }
        objects.extend(
            String::from_utf8_lossy(&listed.stdout)
                .lines()
                .filter_map(|line| line.split(' ').next())
                .filter(|word| is_oid(word))
                .map(str::to_owned),
        );
    }
    Ok(objects)
}

impl MirrorManager {
    /// Proves that `checkout` holds nothing that the mirror does not: its files
    /// are exactly one of `commits`, and its `.git` stores no other object.
    pub(crate) fn prove_checkout(
        &self,
        checkout: &Path,
        mirror: &Path,
        commits: &[String],
    ) -> Proof {
        if !std::fs::symlink_metadata(mirror).is_ok_and(|m| m.is_dir()) {
            return Err(Kept::MissingCommit);
        }
        let git = |args: &[&OsStr]| self.git(mirror, args).map_err(unreadable);
        let files = walk(checkout)?;
        let listed = git(&["rev-list", "--objects", "--no-object-names", "--all"].map(OsStr::new))?;
        if !listed.status.success() {
            return Err(Kept::MirrorIncomplete);
        }
        let listed = String::from_utf8_lossy(&listed.stdout);
        let reachable: HashSet<&str> = listed.lines().collect();

        let mut hashes = HashMap::new();
        let mut first = None;
        let matched = commits.iter().any(|commit| {
            let result = if reachable.contains(commit.as_str()) {
                self.compare(checkout, mirror, commit, &files, &mut hashes)
            } else {
                Err(Kept::MissingCommit)
            };
            match result {
                Ok(()) => true,
                Err(kept) => {
                    first.get_or_insert(kept);
                    false
                }
            }
        });
        if !matched {
            return Err(first.unwrap_or(Kept::MissingCommit));
        }

        let stored = stored_objects(&git, &checkout.join(".git"))?;
        if stored.iter().any(|oid| !reachable.contains(oid.as_str())) {
            return Err(Kept::UnsavedObjects);
        }
        // Reads and re-hashes every object of the mirror, so it comes last.
        let checked = git(&["fsck", "--full", "--no-dangling", "--no-progress"].map(OsStr::new))?;
        if !checked.status.success() {
            return Err(Kept::MirrorIncomplete);
        }
        Ok(())
    }

    /// Whether the files of `checkout` are exactly those of `commit`.
    fn compare(
        &self,
        checkout: &Path,
        mirror: &Path,
        commit: &str,
        files: &Files,
        hashes: &mut HashMap<Vec<u8>, String>,
    ) -> Proof {
        let git = |args: &[&OsStr]| {
            let out = self.git(mirror, args).map_err(unreadable)?;
            if out.status.success() {
                Ok(out.stdout)
            } else {
                Err(Kept::Unreadable)
            }
        };
        let listed = git(&["ls-tree", "-r", "-z", "--full-tree", commit].map(OsStr::new))?;
        let mut tree = Tree::new();
        for record in listed.split(|c| *c == 0).filter(|r| !r.is_empty()) {
            let tab = record
                .iter()
                .position(|c| *c == b'\t')
                .ok_or(Kept::Unreadable)?;
            let head = std::str::from_utf8(&record[..tab]).map_err(unreadable)?;
            let mut words = head.split(' ');
            let mode = words
                .next()
                .and_then(|m| u32::from_str_radix(m, 8).ok())
                .ok_or(Kept::Unreadable)?;
            let oid = words.nth(1).ok_or(Kept::Unreadable)?;
            tree.insert(record[tab + 1..].to_vec(), (mode, oid.to_owned()));
        }
        if tree.values().any(|(mode, _)| *mode == 0o160000) {
            return Err(Kept::Submodule);
        }
        if files.keys().any(|path| !tree.contains_key(path)) {
            return Err(Kept::ExtraFile);
        }
        let mut unhashed = Vec::new();
        for (path, (mode, oid)) in &tree {
            match (files.get(path), mode) {
                (None, _) => return Err(Kept::MissingFile),
                (Some(Found::File { executable }), 0o100644 | 0o100755) => {
                    if cfg!(unix) && *executable != (*mode == 0o100755) {
                        return Err(Kept::Changed);
                    }
                    if !hashes.contains_key(path) {
                        unhashed.push(path);
                    }
                }
                (Some(Found::Link(target)), 0o120000) => {
                    if git(&["cat-file", "blob", oid].map(OsStr::new))? != *target {
                        return Err(Kept::Changed);
                    }
                }
                _ => return Err(Kept::Changed),
            }
        }
        // Batches, within the command line limit of Windows.
        let mut rest = unhashed.as_slice();
        while !rest.is_empty() {
            let mut args: Vec<OsString> = ["hash-object", "--no-filters", "--"]
                .map(OsString::from)
                .to_vec();
            let (mut count, mut length) = (0, 0);
            while count < rest.len() && length < 24_000 {
                let path = checkout.join(relative(rest[count])?).into_os_string();
                length += path.len() + 3;
                args.push(path);
                count += 1;
            }
            let args: Vec<&OsStr> = args.iter().map(OsString::as_os_str).collect();
            let out = git(&args)?;
            let oids: Vec<&str> = std::str::from_utf8(&out)
                .map_err(unreadable)?
                .lines()
                .collect();
            if oids.len() != count {
                return Err(Kept::Unreadable);
            }
            for (path, oid) in rest[..count].iter().zip(oids) {
                hashes.insert((*path).clone(), oid.to_owned());
            }
            rest = &rest[count..];
        }
        let same = tree
            .iter()
            .filter(|(_, (mode, _))| *mode != 0o120000)
            .all(|(path, (_, oid))| hashes.get(path) == Some(oid));
        if same {
            Ok(())
        } else {
            Err(Kept::Changed)
        }
    }
}

impl RunManager {
    /// Whether the worktree of one Attempt is recoverable. Changes nothing.
    pub fn prove_worktree(&self, run_id: &str, attempt_no: u32) -> Result<Proof> {
        let path: String = self.store.read(|db| {
            Ok(db.query_row(
                "SELECT worktree_path FROM attempts WHERE run_id=?1 AND attempt_no=?2",
                params![run_id, attempt_no],
                |r| r.get(0),
            )?)
        })?;
        self.prove_attempt_at(run_id, attempt_no, Path::new(&path))
    }

    /// The proof for one Attempt, with its files at `checkout`.
    pub(crate) fn prove_attempt_at(
        &self,
        run_id: &str,
        attempt_no: u32,
        checkout: &Path,
    ) -> Result<Proof> {
        let run = self.get(run_id)?;
        if !matches!(run.status, RunStatus::Done | RunStatus::Failed) {
            return Ok(Err(Kept::NotFinished));
        }
        let (id, from_sha, busy, possible): (i64, Option<String>, bool, bool) =
            self.store.read(|db| {
                Ok(db.query_row(
                    "SELECT a.id, a.from_sha,
                        EXISTS(SELECT 1 FROM attempts b WHERE b.run_id=a.run_id AND b.status IN ('running','prepared')),
                        EXISTS(SELECT 1 FROM turns t WHERE t.run_id=a.run_id AND (t.status='running' OR t.writer_check='possible'))
                     FROM attempts a WHERE a.run_id=?1 AND a.attempt_no=?2",
                    params![run_id, attempt_no],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
                )?)
            })?;
        if busy {
            return Ok(Err(Kept::NotFinished));
        }
        if possible || self.last_writer_check(id)? != Some(WriterCheck::Excluded) {
            return Ok(Err(Kept::WriterPossible));
        }
        let attempt = self.attempt_git(&run, attempt_no)?;
        let mirror = &attempt.run.mirror;
        if *mirror != self.git.mirror_path(&attempt.run.repo) {
            return Ok(Err(Kept::MissingCommit));
        }
        // The accepted Attempt must still match its result. Another one may
        // match its own branch in the mirror, or the commit it started from.
        let commits = match &run.result_sha {
            Some(result) if run.accepted_attempt_id == Some(id) => vec![result.clone()],
            _ => {
                let tip = self.git.ref_tip(mirror, &attempt.full_ref()).ok().flatten();
                tip.into_iter()
                    .chain(from_sha)
                    .chain([run.base_sha.clone()])
                    .collect()
            }
        };
        Ok(self.git.prove_checkout(checkout, mirror, &commits))
    }
}
