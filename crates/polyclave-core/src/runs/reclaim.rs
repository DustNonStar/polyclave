//! Whether a finished Attempt's worktree can be rebuilt from the host mirror.
//!
//! The Worker controls the worktree and its Git configuration, so no command
//! here runs inside it. Git runs in the mirror and reads worktree files as
//! bytes (`--no-filters`). The worktree's index is never consulted, so
//! `assume-unchanged`, `skip-worktree`, ignore rules and filters hide nothing.
//! What cannot be shown to be in the mirror keeps the worktree.
//!
//! Branch cleanup may delete the mirror refs of a delivered Run at any time,
//! and Git may then prune its commits. Before a worktree is removed, the host
//! therefore keeps the matched commit under `refs/reclaimed/<run>/a<n>`, a
//! prefix that no cleanup lists. The ref stays, also when the worktree is put
//! back, and goes with the mirror when its project is deleted.

use super::*;
use crate::worktree::BuildReceipt;
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    ffi::{OsStr, OsString},
    process::Output,
    sync::MutexGuard,
};

// Retention periods, trial values (D13, D19). Both count from times the ledger
// stores, so a restart does not move them.

/// Every worktree is kept this long after its Ticket ended. An open Ticket
/// keeps all of its worktrees.
const RETAIN_AFTER_TICKET_SECS: i64 = 24 * 3600;
/// Failed, interrupted, cancelled and superseded work is also kept this long
/// after its Run ended.
const RETAIN_UNSUCCESSFUL_SECS: i64 = 7 * 24 * 3600;

/// The scheduling gate and the activity lock, released in that order.
type Locks<'a> = (
    MutexGuard<'a, ()>,
    Option<MutexGuard<'a, crate::runner::Active>>,
);

/// Where a pass can be interrupted, for tests.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    /// Proven, not yet moved.
    Proven,
    /// Moved aside, not yet proven there.
    Moved,
    /// Marked for deletion, not yet deleted.
    Marked,
}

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

/// The commit of the mirror that a worktree equals, or why it stays.
type Matched = std::result::Result<String, Kept>;

/// Which mirrors fsck read without fault in one pass. Reading a whole mirror is
/// slow, so it happens once per pass. Reachability is checked for every proof.
pub(crate) type Fsck = HashMap<PathBuf, bool>;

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
                if !prefix.is_empty() {
                    return Err(Kept::NestedRepository);
                }
                // Another spelling is not the directory that is checked below.
                if name != b".git" {
                    return Err(Kept::GitState);
                }
                continue;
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

/// The object IDs stored in a worktree's `.git`, loose and packed, and one of
/// the loose ones. Only what Git itself writes there may be present. The content
/// of packed objects is verified here, that of loose ones is not.
fn stored_objects(
    git: &dyn Fn(&[&OsStr]) -> std::result::Result<Output, Kept>,
    git_dir: &Path,
) -> std::result::Result<(HashSet<String>, Option<String>), Kept> {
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
    let mut loose = None;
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
                    // Only beside its pack and index.
                    Some((stem, "rev")) => {
                        packs.entry(stem.to_owned()).or_default();
                        true
                    }
                    _ => false,
                },
                ["objects", start, rest] if start.len() == 2 => {
                    let oid = format!("{start}{rest}");
                    let valid = is_oid(&oid);
                    loose = Some(oid.clone());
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
    Ok((objects, loose))
}

impl MirrorManager {
    /// Hashes every object stored below `objects` again, since a loose one is
    /// only listed by its file name. Git runs in an empty repository of the
    /// host that borrows them, so that no setting of the worktree applies.
    fn verify_objects(&self, objects: &Path, one: &str) -> Proof {
        struct Scratch(PathBuf);
        impl Drop for Scratch {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let name = format!("fsck-{}", uuid::Uuid::new_v4().simple());
        let scratch = Scratch(self.root.join("commit-stage").join(name));
        let git = |dir: &Path, args: &[&OsStr]| self.git(dir, args).map_err(unreadable);
        let mut init: Vec<&OsStr> = ["init", "--bare", "--template="].map(OsStr::new).into();
        init.push(scratch.0.as_os_str());
        if !git(&self.root, &init)?.status.success() {
            return Err(Kept::Unreadable);
        }
        // One path per line.
        let mut line = objects.as_os_str().as_encoded_bytes().to_vec();
        if line.contains(&b'\n') {
            return Err(Kept::Unreadable);
        }
        line.push(b'\n');
        std::fs::write(scratch.0.join("objects/info/alternates"), line).map_err(unreadable)?;
        let fsck = ["fsck", "--full", "--no-dangling", "--no-progress"].map(OsStr::new);
        if !git(&scratch.0, &fsck)?.status.success() {
            return Err(Kept::GitState);
        }
        // Git skips a borrowed folder that it cannot use, and fsck then passes.
        let seen = git(&scratch.0, &["cat-file", "-e", one].map(OsStr::new))?;
        if !seen.status.success() {
            return Err(Kept::Unreadable);
        }
        Ok(())
    }

    /// Proves that `checkout` holds nothing that the mirror does not: its files
    /// are exactly one of `commits`, and its `.git` stores no other object.
    /// Returns that commit.
    fn prove_checkout(
        &self,
        checkout: &Path,
        mirror: &Path,
        commits: &[String],
        fsck: &mut Fsck,
    ) -> Matched {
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
        let matched = commits.iter().find(|commit| {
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
        let Some(matched) = matched else {
            return Err(first.unwrap_or(Kept::MissingCommit));
        };

        let git_dir = checkout.join(".git");
        let (stored, loose) = stored_objects(&git, &git_dir)?;
        if stored.iter().any(|oid| !reachable.contains(oid.as_str())) {
            return Err(Kept::UnsavedObjects);
        }
        if let Some(one) = loose {
            self.verify_objects(&git_dir.join("objects"), &one)?;
        }
        // Reads and re-hashes every object of the mirror, so it comes last.
        let complete = match fsck.get(mirror) {
            Some(complete) => *complete,
            None => {
                let args = ["fsck", "--full", "--no-dangling", "--no-progress"].map(OsStr::new);
                let complete = git(&args)?.status.success();
                fsck.insert(mirror.to_path_buf(), complete);
                complete
            }
        };
        if !complete {
            return Err(Kept::MirrorIncomplete);
        }
        Ok(matched.clone())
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
        let path = Path::new(&path);
        let proof = self.prove_attempt_at(run_id, attempt_no, path, None, &mut Fsck::new())?;
        Ok(proof.map(drop))
    }

    /// The proof for one Attempt, with its files at `checkout`. With `held`,
    /// only that commit, which a ref of the host keeps, can prove it.
    fn prove_attempt_at(
        &self,
        run_id: &str,
        attempt_no: u32,
        checkout: &Path,
        held: Option<&str>,
        fsck: &mut Fsck,
    ) -> Result<Matched> {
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
            Some(result) if run.accepted_attempt_id == Some(id) => {
                if held.is_some_and(|held| held != result) {
                    return Ok(Err(Kept::MissingCommit));
                }
                vec![result.clone()]
            }
            _ if held.is_some() => held.map(str::to_owned).into_iter().collect(),
            _ => {
                let tip = self.git.ref_tip(mirror, &attempt.full_ref()).ok().flatten();
                tip.into_iter()
                    .chain(from_sha)
                    .chain([run.base_sha.clone()])
                    .collect()
            }
        };
        Ok(self.git.prove_checkout(checkout, mirror, &commits, fsck))
    }

    /// The mirror of one Attempt and the ref that keeps its reclaimed commit.
    fn reclaimed_ref(&self, run_id: &str, attempt_no: u32) -> Result<(PathBuf, String)> {
        let attempt = self.attempt_git(&self.get(run_id)?, attempt_no)?;
        let name = format!("refs/reclaimed/{run_id}/a{attempt_no}");
        Ok((attempt.run.mirror, name))
    }

    /// Removes the marked worktrees whose retention ended and that are proven
    /// recoverable.
    ///
    /// Each is proven, moved aside under the locks of the build directory
    /// sweep, proven again where no path leads a writer to it, and only then
    /// marked for deletion. Until that mark, a failed check or a restart puts it
    /// back. An Attempt worktree is a checkout of its own, not a linked worktree
    /// of the mirror, so the mirror holds no registration of it to remove.
    pub(crate) fn reclaim_worktrees(
        &self,
        now: std::time::SystemTime,
        jobs: Option<&Mutex<crate::runner::Active>>,
        reached: &dyn Fn(Step),
    ) -> Result<BuildDirSweep> {
        let io = |_| Error::Invalid("cannot read the cache registry");
        let now = now
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(|_| Error::Invalid("invalid sweep time"))?
            .as_secs() as i64;
        let mut sweep = BuildDirSweep::default();
        let (receipts, invalid) = BuildReceipt::worktrees(&self.git.root).map_err(io)?;
        for _ in 0..invalid {
            sweep.keep("invalid_receipt");
        }
        let mut marked = HashSet::new();
        let mut fsck = Fsck::new();
        for receipt in receipts {
            marked.insert((receipt.run_id().to_owned(), receipt.attempt_no()));
            if self.ensure_accepting().is_err() {
                break;
            }
            let kept = self
                .reclaim_one(&receipt, now, jobs, &mut fsck, reached)
                .unwrap_or_else(|e| {
                    eprintln!("worktree retained: {e}");
                    Some("unreadable")
                });
            if let Some(reason) = kept {
                // These are failures of the job, not protected worktrees.
                sweep.eligible += usize::from(matches!(
                    reason,
                    "unreadable" | "reference_failed" | "claim_failed" | "restore_failed"
                ));
                sweep.keep(reason);
            }
        }
        // This pass's claims and any an earlier one did not finish.
        let (claims, invalid) = BuildReceipt::claimed_worktrees(&self.git.root).map_err(io)?;
        for _ in 0..invalid {
            sweep.keep("invalid_receipt");
        }
        for claim in claims {
            marked.insert((claim.run_id().to_owned(), claim.attempt_no()));
            let gone = claim.only_receipt_left();
            let mut freed = 0;
            let removed = claim.remove(&mut freed);
            sweep.eligible += 1;
            sweep.bytes = sweep.bytes.saturating_add(freed);
            match removed {
                Ok(()) => {
                    sweep.removed += 1;
                    sweep.gone += usize::from(gone);
                }
                Err(e) => {
                    eprintln!("worktree retained: {e}");
                    sweep.keep("removal_failed");
                }
            }
        }
        let unmarked = self.unmarked_worktrees(&marked)?;
        if self.unmarked_changed(&unmarked)? && !unmarked.is_empty() {
            eprintln!("worktrees that need approval: {}", unmarked.join(" "));
        }
        for _ in unmarked {
            sweep.keep("needs_approval");
        }
        Ok(sweep)
    }

    /// Whether these are other names than the last pass of this process saw, so
    /// that the hourly pass does not log them again.
    pub(crate) fn unmarked_changed(&self, names: &[String]) -> Result<bool> {
        let mut logged = self.unmarked_logged.lock().map_err(|_| Error::Closed)?;
        let changed = *logged != names;
        if changed {
            *logged = names.to_vec();
        }
        Ok(changed)
    }

    /// The Attempts with a worktree that no host marked at its creation. Their
    /// removal is the user's decision.
    fn unmarked_worktrees(&self, marked: &HashSet<(String, u32)>) -> Result<Vec<String>> {
        let attempts: Vec<(String, u32)> = self.store.read(|db| {
            let mut stmt = db.prepare(
                "SELECT run_id,attempt_no FROM attempts WHERE status NOT IN ('running','prepared')
                 ORDER BY id",
            )?;
            let rows = stmt
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<rusqlite::Result<_>>()?;
            Ok(rows)
        })?;
        let parent = self.git.root.join("worktrees");
        Ok(attempts
            .into_iter()
            .filter(|attempt| !marked.contains(attempt))
            .map(|(run, number)| format!("{run}-a{number}"))
            .filter(|name| std::fs::symlink_metadata(parent.join(name)).is_ok())
            .collect())
    }

    /// Why one marked worktree stays. `None` means it is marked for deletion,
    /// or was already gone.
    fn reclaim_one(
        &self,
        receipt: &BuildReceipt,
        now: i64,
        jobs: Option<&Mutex<crate::runner::Active>>,
        fsck: &mut Fsck,
        reached: &dyn Fn(Step),
    ) -> Result<Option<&'static str>> {
        let io = |_| Error::Invalid("cannot inspect the worktree");
        let (run, number) = (receipt.run_id(), receipt.attempt_no());
        let (path, aside) = (receipt.path(), receipt.quarantine());
        let present = |path: &Path| match std::fs::symlink_metadata(path) {
            Ok(_) => Ok(true),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(e) => Err(io(e)),
        };
        match (present(path)?, present(&aside)?) {
            // Removed with its project, or by hand.
            (false, false) => {
                receipt.forget().map_err(io)?;
                return Ok(None);
            }
            (true, true) => return Ok(Some("replaced")),
            (true, false) => {
                if let Some(why) = self.retention(run, number, path, now)? {
                    return Ok(Some(why));
                }
                if !receipt.holds(path) {
                    return Ok(Some("replaced"));
                }
                let matched = match self.prove_attempt_at(run, number, path, None, fsck)? {
                    Ok(matched) => matched,
                    Err(kept) => return Ok(Some(kept.as_str())),
                };
                reached(Step::Proven);
                let _held = match self.reclaim_locks(jobs, run)? {
                    Ok(locks) => locks,
                    Err(why) => return Ok(Some(why)),
                };
                if let Some(why) = self.retention(run, number, path, now)? {
                    return Ok(Some(why));
                }
                if !receipt.holds(path) {
                    return Ok(Some("replaced"));
                }
                // From here on the commit outlives the refs that branch cleanup
                // deletes. This fails if Git has pruned it since the proof.
                let (mirror, name) = self.reclaimed_ref(run, number)?;
                let keep = ["update-ref", "--no-deref", &name, &matched];
                let kept = self.git.git(&mirror, keep);
                if !kept.is_ok_and(|out| out.status.success()) {
                    return Ok(Some("reference_failed"));
                }
                if receipt.move_aside().is_err() {
                    return Ok(Some("claim_failed"));
                }
            }
            // Moved aside by this pass or a stopped one, and not yet proven.
            (false, true) => {}
        }
        reached(Step::Moved);
        if !receipt.holds(&aside) {
            return Ok(Some("replaced"));
        }
        // The check right before the deletion mark.
        let mut kept = match self.retention(run, number, path, now)? {
            Some(why) => Some(why),
            // Without the ref there is no removal.
            None => {
                let (mirror, name) = self.reclaimed_ref(run, number)?;
                match self.git.ref_tip(&mirror, &name).ok().flatten() {
                    Some(held) => self
                        .prove_attempt_at(run, number, &aside, Some(&held), fsck)?
                        .err()
                        .map(Kept::as_str),
                    None => Some(Kept::MissingCommit.as_str()),
                }
            }
        };
        let locks = match self.reclaim_locks(jobs, run)? {
            Ok(locks) => locks,
            Err(why) => return Ok(Some(why)),
        };
        if kept.is_none() {
            kept = self.retention(run, number, path, now)?;
        }
        if kept.is_some() {
            if receipt.restore().is_err() {
                return Ok(Some("restore_failed"));
            }
            return Ok(kept);
        }
        if receipt.promote().is_err() {
            return Ok(Some("claim_failed"));
        }
        drop(locks);
        reached(Step::Marked);
        Ok(None)
    }

    /// The locks of the build directory sweep, in its order: activity, then the
    /// scheduling gate, which is never waited for.
    fn reclaim_locks<'a>(
        &'a self,
        jobs: Option<&'a Mutex<crate::runner::Active>>,
        run: &str,
    ) -> Result<std::result::Result<Locks<'a>, &'static str>> {
        let jobs = jobs
            .map(|jobs| jobs.lock().map_err(|_| Error::Closed))
            .transpose()?;
        if jobs.as_ref().is_some_and(|m| m.contains_key(run)) {
            return Ok(Err("live"));
        }
        Ok(match self.gate.try_lock() {
            Ok(gate) => Ok((gate, jobs)),
            Err(_) => Err("busy"),
        })
    }

    /// Why the ledger still needs a worktree, if it does.
    fn retention(
        &self,
        run_id: &str,
        attempt_no: u32,
        path: &Path,
        now: i64,
    ) -> Result<Option<&'static str>> {
        type Row = (String, String, String, String, bool, bool, bool, bool, bool);
        let row: Option<Row> = self.store.read(|db| {
            Ok(db
                .query_row(
                    "SELECT a.worktree_path, r.status, t.status, a.status,
                        COALESCE(julianday(t.updated_at)<=julianday(?3,'unixepoch'),0),
                        COALESCE(julianday(r.updated_at)<=julianday(?4,'unixepoch'),0),
                        EXISTS(SELECT 1 FROM runs o WHERE o.ticket_id=r.ticket_id AND o.status IN ('pending','running')),
                        EXISTS(SELECT 1 FROM attempts b WHERE b.run_id=r.id AND b.status IN ('running','prepared')),
                        EXISTS(SELECT 1 FROM turns u WHERE u.run_id=r.id AND (u.status='running' OR u.writer_check='possible'))
                     FROM runs r JOIN attempts a ON a.run_id=r.id JOIN tickets t ON t.id=r.ticket_id
                     WHERE r.id=?1 AND a.attempt_no=?2",
                    params![
                        run_id,
                        attempt_no,
                        now - RETAIN_AFTER_TICKET_SECS,
                        now - RETAIN_UNSUCCESSFUL_SECS
                    ],
                    |r| {
                        Ok((
                            r.get(0)?,
                            r.get(1)?,
                            r.get(2)?,
                            r.get(3)?,
                            r.get(4)?,
                            r.get(5)?,
                            r.get(6)?,
                            r.get(7)?,
                            r.get(8)?,
                        ))
                    },
                )
                .optional()?)
        })?;
        let Some((stored, run, ticket, attempt, ticket_old, run_old, sibling, unsettled, possible)) =
            row
        else {
            return Ok(Some("run_missing"));
        };
        let unsuccessful = run == "failed" || ticket == "cancelled" || attempt != "completed";
        Ok(if Path::new(&stored) != path {
            Some("replaced")
        } else if !matches!(ticket.as_str(), "done" | "cancelled") || sibling {
            Some("open_ticket")
        } else if !matches!(run.as_str(), "done" | "failed") || unsettled {
            Some(Kept::NotFinished.as_str())
        } else if possible {
            Some(Kept::WriterPossible.as_str())
        } else if !ticket_old || (unsuccessful && !run_old) {
            Some("not_due")
        } else {
            None
        })
    }
}
