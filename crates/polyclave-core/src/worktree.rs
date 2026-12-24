use crate::{
    mirror::{ensure_real, validate_attempt, validate_oid, AttemptGit, MirrorManager},
    GitError,
};
use polyclave_os::{canonical_real_path, create_private_dir, resolve_cli_binary};
use sha2::{Digest, Sha256};
use std::{
    ffi::{OsStr, OsString},
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
};

/// Resolves the Polyclave cache directory for a given state root when no
/// explicit platform cache override was provided.
pub fn default_cache_dir_for_state(state: &Path) -> PathBuf {
    if let Some(val) = std::env::var_os("POLYCLAVE_CACHE_DIR").filter(|v| !v.is_empty()) {
        return PathBuf::from(val);
    }
    state.join("cache")
}

/// Root directory holding host-owned per-project shared Cargo `CARGO_TARGET_DIR` caches.
pub fn shared_cargo_target_root(cache_dir: &Path) -> PathBuf {
    cache_dir.join("cargo-target")
}

/// Returns the deterministic host-owned shared Cargo target directory for `project_root`
/// under `cache_dir` (never inside the user's checkout `target/`).
pub fn shared_cargo_target_dir(cache_dir: &Path, project_root: &Path) -> PathBuf {
    let canonical =
        canonical_real_path(project_root).unwrap_or_else(|_| project_root.to_path_buf());
    let digest = Sha256::digest(canonical.to_string_lossy().as_bytes());
    let hex: String = digest.iter().take(8).map(|b| format!("{b:02x}")).collect();
    let slug: String = canonical
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("repo")
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .take(32)
        .collect();
    let slug = if slug.is_empty() { "repo" } else { &slug };
    shared_cargo_target_root(cache_dir).join(format!("{slug}-{hex}"))
}

/// Nearest existing ancestor of `path` so `statvfs`/`GetDiskFreeSpaceExW` works
/// even before a cache directory has been created.
pub fn existing_ancestor(path: &Path) -> &Path {
    for ancestor in path.ancestors() {
        if !ancestor.as_os_str().is_empty() && std::fs::symlink_metadata(ancestor).is_ok() {
            return ancestor;
        }
    }
    path
}

pub(crate) fn prepare_shared_cache(state: &Path, cache: &Path, repo: &Path, target: &Path) {
    let cargo = shared_cargo_target_root(cache);
    for path in [cache, &cargo] {
        if !path.exists() && create_private_dir(path).is_err() {
            return;
        }
        if directory_id(path).is_err() {
            return;
        }
    }
    if !target.exists() {
        // An incomplete registration leaves an unowned, unsweepable cache.
        let _ = create_build_cache(state, repo, target, &[]);
    }
}

/// Ownership receipts live outside Worker-writable roots. A cache name, ignored
/// file, old timestamp or a previous public sweep prefix grants no authority.
/// Only exact host-created entries are disposable; a producer that cannot
/// attest all its outputs leaves the directory for explicit recovery instead.
#[derive(serde::Serialize, serde::Deserialize)]
struct CacheOwner {
    owner: PathBuf,
    owner_id: String,
    path: PathBuf,
    directory_id: String,
    files: std::collections::BTreeMap<String, (u64, String)>,
}

fn directory_id(path: &Path) -> std::io::Result<String> {
    let m = std::fs::symlink_metadata(path)?;
    if !m.is_dir() || m.is_symlink() || !polyclave_os::is_owned_by_current_user(&m) {
        return Err(std::io::Error::other("cache identity unavailable"));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        Ok(format!("{}:{}:{:?}", m.dev(), m.ino(), m.created().ok()))
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        // Junctions, like directory symlinks, are not owned cache roots.
        if m.file_attributes() & 0x400 != 0 || m.creation_time() == 0 {
            return Err(std::io::Error::other("cache identity unavailable"));
        }
        Ok(m.creation_time().to_string())
    }
}

fn cache_record(state: &Path, path: &Path) -> std::io::Result<(PathBuf, PathBuf)> {
    let parent = path
        .parent()
        .ok_or_else(|| std::io::Error::other("missing cache parent"))?;
    let leaf = path
        .file_name()
        .ok_or_else(|| std::io::Error::other("missing cache name"))?;
    let path = canonical_real_path(parent)?.join(leaf);
    let hash = Sha256::digest(path.as_os_str().as_encoded_bytes());
    let registry = state.join("cache-owners");
    directory_id(&registry)?;
    Ok((path, registry.join(format!("{hash:x}.json"))))
}

fn cache_leaf(name: &str) -> bool {
    Path::new(name).file_name() == Some(OsStr::new(name)) && !name.contains(['/', '\\', ':'])
}

/// Create, never adopt, a private cache and record exactly what the host
/// created. Project-generated target/dist/node_modules are not registered.
pub fn create_build_cache(
    state: &Path,
    owner: &Path,
    path: &Path,
    files: &[(&str, &[u8])],
) -> std::io::Result<()> {
    use polyclave_os::write_private_file;
    match create_private_dir(&state.join("cache-owners")) {
        Ok(()) => (),
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => (),
        Err(e) => return Err(e),
    }
    let (path, record) = cache_record(state, path)?;
    let owner = canonical_real_path(owner)?;
    let owner_id = directory_id(&owner)?;
    if record.try_exists()? || files.iter().any(|(name, _)| !cache_leaf(name)) {
        return Err(std::io::Error::other(
            "cache ownership already reserved or invalid",
        ));
    }
    create_private_dir(&path)?;
    let mut proof = CacheOwner {
        owner,
        owner_id,
        directory_id: directory_id(&path)?,
        path,
        files: Default::default(),
    };
    for (name, bytes) in files {
        write_private_file(&proof.path.join(name), bytes)?;
        proof.files.insert(
            (*name).to_owned(),
            (bytes.len() as u64, format!("{:x}", Sha256::digest(bytes))),
        );
    }
    write_private_file(&record, &serde_json::to_vec(&proof)?)
}

#[derive(PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
enum WholeKind {
    /// An Attempt worktree. Its receipt marks it as created by a host that
    /// can reclaim it, see `runs::reclaim`.
    Worktree,
    WholeDirectory,
}

/// Receipt for a host-created directory whose whole content is build output of
/// one Attempt. It lists no files and has its own record name, so the
/// exact-content sweep ([`SweptCache`]) can neither find nor parse it.
#[derive(serde::Serialize, serde::Deserialize)]
struct WholeDirectoryOwner {
    kind: WholeKind,
    run_id: String,
    attempt_no: u32,
    path: PathBuf,
    directory_id: String,
    /// Boot of the latest launch that was given this directory.
    boot_epoch: String,
}

/// A receipt for a registered directory, and one for a directory the sweep has
/// moved into the registry and still has to delete.
const RECEIPT: &str = ".whole.json";
const CLAIM: &str = ".reclaim.json";
const TREE_RECEIPT: &str = ".tree.json";
const TREE_CLAIM: &str = ".tree-reclaim.json";

/// [`directory_id`], with the macOS device number, which can change across a
/// restart, replaced by the volume UUID.
fn whole_directory_id(path: &Path) -> std::io::Result<String> {
    let id = directory_id(path)?;
    #[cfg(target_os = "macos")]
    let id = match id.split_once(':') {
        Some((_, rest)) => format!("{}:{rest}", polyclave_os::volume_uuid(path)?),
        None => return Err(std::io::Error::other("cache identity unavailable")),
    };
    Ok(id)
}

fn missing(path: &Path) -> std::io::Result<bool> {
    match std::fs::symlink_metadata(path) {
        Ok(_) => Ok(false),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(true),
        Err(e) => Err(e),
    }
}

/// The claim receipt for one directory instance, so that a fresh registration
/// of the same path never collides with a deletion still in progress. The
/// claimed directory has the same name without `.json`.
fn claim_record(record: &Path, directory_id: &str) -> PathBuf {
    let name = record.file_name().unwrap_or_default().to_string_lossy();
    let (stem, claim) = match name.strip_suffix(TREE_RECEIPT) {
        Some(stem) => (stem, TREE_CLAIM),
        None => (name.strip_suffix(RECEIPT).unwrap_or(&name), CLAIM),
    };
    let tag = format!("{:x}", Sha256::digest(directory_id.as_bytes()));
    record.with_file_name(format!("{stem}.{}{claim}", &tag[..16]))
}

/// Nothing is at the registered path: finish a claim that stopped between its
/// two renames, or drop a receipt for nothing. The caller holds the Run's
/// reservation or the lock that grants it.
fn retire_receipt(record: &Path, proof: &WholeDirectoryOwner) -> std::io::Result<()> {
    let claim = claim_record(record, &proof.directory_id);
    if missing(&claim.with_extension(""))? {
        std::fs::remove_file(record)
    } else {
        std::fs::rename(record, claim)
    }
}

fn private_dir_if_missing(path: &Path) -> std::io::Result<()> {
    match create_private_dir(path) {
        Err(e) if e.kind() != std::io::ErrorKind::AlreadyExists => Err(e),
        // Refuses a link or a file that stands where the directory belongs.
        _ => directory_id(path).map(drop),
    }
}

/// Creates and registers the Attempt's build directory, or confirms the one a
/// previous turn registered. An existing directory with content is never adopted.
pub(crate) fn prepare_attempt_build(
    state: &Path,
    worktree: &Path,
    run_id: &str,
    attempt_no: u32,
    boot_epoch: &str,
) -> std::io::Result<()> {
    let refused = std::io::Error::other;
    let target = polyclave_adapters::attempt_build_target(state, worktree)
        .ok_or_else(|| refused("missing worktree name"))?;
    let root = target
        .parent()
        .ok_or_else(|| refused("missing build parent"))?;
    private_dir_if_missing(&state.join("attempt-build"))?;
    private_dir_if_missing(&state.join("cache-owners"))?;
    let (path, record) = cache_record(state, root)?;
    let record = record.with_extension("whole.json");
    let register = || {
        register_whole_directory(
            &record,
            &WholeDirectoryOwner {
                kind: WholeKind::WholeDirectory,
                run_id: run_id.to_owned(),
                attempt_no,
                path: path.clone(),
                directory_id: whole_directory_id(&path)?,
                boot_epoch: boot_epoch.to_owned(),
            },
        )
    };
    let registered = match std::fs::read(&record) {
        Ok(bytes) => {
            let proof: WholeDirectoryOwner = serde_json::from_slice(&bytes)?;
            if proof.kind != WholeKind::WholeDirectory
                || proof.run_id != run_id
                || proof.attempt_no != attempt_no
                || proof.path != path
            {
                return Err(refused("build directory receipt does not match"));
            }
            if missing(&path)? {
                // Swept, or removed by hand. Nothing here can be adopted.
                retire_receipt(&record, &proof)?;
                false
            } else if proof.directory_id != whole_directory_id(&path)? {
                return Err(refused("registered build directory was replaced"));
            } else {
                true
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => false,
        Err(e) => return Err(e),
    };
    if registered {
        register()?;
    } else {
        // A crash before registration can leave an empty directory.
        // `remove_dir` cannot remove anything that has content.
        let _ = std::fs::remove_dir(&path);
        create_private_dir(&path)?;
        if let Err(e) = register() {
            let _ = std::fs::remove_dir(&path);
            return Err(e);
        }
    }
    // Recreated when an earlier turn removed it.
    private_dir_if_missing(&target)
}

/// Marks a worktree that this host has just created. Only a marked one is ever
/// reclaimed, and only while it is still this directory.
pub(crate) fn mark_worktree(
    state: &Path,
    worktree: &Path,
    run_id: &str,
    attempt_no: u32,
) -> std::io::Result<()> {
    private_dir_if_missing(&state.join("cache-owners"))?;
    let (path, record) = cache_record(state, worktree)?;
    register_whole_directory(
        &record.with_extension("tree.json"),
        &WholeDirectoryOwner {
            kind: WholeKind::Worktree,
            run_id: run_id.to_owned(),
            attempt_no,
            directory_id: whole_directory_id(&path)?,
            path,
            boot_epoch: String::new(),
        },
    )
}

fn register_whole_directory(record: &Path, proof: &WholeDirectoryOwner) -> std::io::Result<()> {
    // Rename, so a crash cannot leave a truncated receipt.
    let staged = record.with_extension("tmp");
    let _ = std::fs::remove_file(&staged);
    polyclave_os::write_private_file(&staged, &serde_json::to_vec(proof)?)?;
    std::fs::rename(&staged, record)
}

/// One whole-directory receipt, registered ([`BuildReceipt::registered`]) or
/// claimed ([`BuildReceipt::claimed`]). Attempt worktrees use the same receipts
/// under their own names. The registry is listed, not the Run
/// rows, so that the receipts of deleted projects are found too.
pub(crate) struct BuildReceipt {
    record: PathBuf,
    proof: WholeDirectoryOwner,
}

impl BuildReceipt {
    pub(crate) fn registered(state: &Path) -> std::io::Result<(Vec<Self>, usize)> {
        Self::list(state, RECEIPT)
    }

    pub(crate) fn claimed(state: &Path) -> std::io::Result<(Vec<Self>, usize)> {
        Self::list(state, CLAIM)
    }

    /// The receipts with `suffix`, and how many of them cannot be trusted.
    fn list(state: &Path, suffix: &str) -> std::io::Result<(Vec<Self>, usize)> {
        let registry = state.join("cache-owners");
        if missing(&registry)? {
            return Ok((Vec::new(), 0));
        }
        directory_id(&registry)?;
        let claimed = matches!(suffix, CLAIM | TREE_CLAIM);
        let (kind, parent, registered) = if matches!(suffix, TREE_RECEIPT | TREE_CLAIM) {
            (WholeKind::Worktree, "worktrees", TREE_RECEIPT)
        } else {
            (WholeKind::WholeDirectory, "attempt-build", RECEIPT)
        };
        let parent = canonical_real_path(state)?.join(parent);
        let (mut receipts, mut invalid) = (Vec::new(), 0);
        for entry in std::fs::read_dir(&registry)? {
            let entry = entry?;
            let name = entry.file_name();
            let Some(name) = name.to_str().filter(|name| name.ends_with(suffix)) else {
                continue;
            };
            let proof = entry
                .file_type()
                .ok()
                .filter(|kind| kind.is_file())
                .and_then(|_| std::fs::read(entry.path()).ok())
                .and_then(|bytes| serde_json::from_slice::<WholeDirectoryOwner>(&bytes).ok())
                .filter(|proof| {
                    let leaf = format!("{}-a{}", proof.run_id, proof.attempt_no);
                    let hash = Sha256::digest(proof.path.as_os_str().as_encoded_bytes());
                    // Exactly the name the host writes for this proof.
                    let receipt = PathBuf::from(format!("{hash:x}{registered}"));
                    let written = if claimed {
                        claim_record(&receipt, &proof.directory_id)
                    } else {
                        receipt
                    };
                    proof.kind == kind
                        && !proof.run_id.is_empty()
                        && proof.run_id.bytes().all(|c| c.is_ascii_alphanumeric())
                        && proof.path == parent.join(leaf)
                        && written.as_os_str() == name
                });
            match proof {
                Some(proof) => receipts.push(Self {
                    record: entry.path(),
                    proof,
                }),
                None => invalid += 1,
            }
        }
        Ok((receipts, invalid))
    }

    pub(crate) fn run_id(&self) -> &str {
        &self.proof.run_id
    }

    pub(crate) fn attempt_no(&self) -> u32 {
        self.proof.attempt_no
    }

    pub(crate) fn boot_epoch(&self) -> &str {
        &self.proof.boot_epoch
    }

    /// When the latest launch registered the directory.
    pub(crate) fn registered_at(&self) -> std::io::Result<std::time::SystemTime> {
        std::fs::metadata(&self.record)?.modified()
    }

    /// Whether nothing is at the registered path, retiring the receipt if so.
    /// Only under the scheduling locks.
    pub(crate) fn retire_if_gone(&self) -> std::io::Result<bool> {
        let gone = missing(&self.proof.path)?;
        if gone {
            retire_receipt(&self.record, &self.proof)?;
        }
        Ok(gone)
    }

    pub(crate) fn record(&self) -> &Path {
        &self.record
    }

    pub(crate) fn worktrees(state: &Path) -> std::io::Result<(Vec<Self>, usize)> {
        Self::list(state, TREE_RECEIPT)
    }

    pub(crate) fn claimed_worktrees(state: &Path) -> std::io::Result<(Vec<Self>, usize)> {
        Self::list(state, TREE_CLAIM)
    }

    /// The registered path.
    pub(crate) fn path(&self) -> &Path {
        &self.proof.path
    }

    /// Where a registered directory is moved to.
    pub(crate) fn quarantine(&self) -> PathBuf {
        claim_record(&self.record, &self.proof.directory_id).with_extension("")
    }

    /// Whether `path` is the registered directory itself, under a real parent.
    pub(crate) fn holds(&self, path: &Path) -> bool {
        path.parent().is_some_and(|p| directory_id(p).is_ok())
            && whole_directory_id(path).is_ok_and(|id| id == self.proof.directory_id)
    }

    // A worktree is proven again between the two renames of `claim`, so they
    // are separate steps. Until `promote`, nothing may delete it. All three run
    // only under the scheduling locks.

    pub(crate) fn move_aside(&self) -> std::io::Result<()> {
        std::fs::rename(&self.proof.path, self.quarantine())
    }

    pub(crate) fn restore(&self) -> std::io::Result<()> {
        if !missing(&self.proof.path)? {
            return Err(std::io::Error::other("the path is taken"));
        }
        std::fs::rename(self.quarantine(), &self.proof.path)
    }

    /// Marks the moved directory for deletion by [`BuildReceipt::remove`].
    pub(crate) fn promote(&self) -> std::io::Result<()> {
        std::fs::rename(
            &self.record,
            claim_record(&self.record, &self.proof.directory_id),
        )
    }

    /// Drops the receipt of a directory that is nowhere.
    pub(crate) fn forget(&self) -> std::io::Result<()> {
        std::fs::remove_file(&self.record)
    }

    /// The receipt of this directory after [`BuildReceipt::claim`].
    pub(crate) fn into_claim(mut self) -> Self {
        self.record = claim_record(&self.record, &self.proof.directory_id);
        self
    }

    /// Whether a claimed directory is already gone and only its receipt is left.
    pub(crate) fn only_receipt_left(&self) -> bool {
        missing(&self.record.with_extension("")).unwrap_or(false)
    }

    /// Quarantines the directory, then its receipt. Only under the scheduling
    /// locks, and only when no writer may remain. A refusal names why. Returns
    /// the claim receipt of a directory without any file in it.
    pub(crate) fn claim(&self) -> Result<Option<PathBuf>, &'static str> {
        let path = &self.proof.path;
        if !self.holds(path) {
            return Err("replaced");
        }
        // The Worker can write only below `target`, so anything beside it is
        // not this Attempt's build output.
        for entry in std::fs::read_dir(path).map_err(|_| "unreadable")? {
            if entry.map_err(|_| "unreadable")?.file_name() != "target" {
                return Err("unknown_entry");
            }
        }
        let claim = claim_record(&self.record, &self.proof.directory_id);
        let empty = !holds_a_file(path);
        std::fs::rename(path, claim.with_extension("")).map_err(|_| "claim_failed")?;
        // A stop from here on is finished by `retire_receipt`.
        std::fs::rename(&self.record, &claim).map_err(|_| "claim_failed")?;
        Ok(empty.then_some(claim))
    }

    /// Deletes a claimed directory; the receipt goes last. Needs no lock: no
    /// launch uses either name.
    pub(crate) fn remove(&self, freed: &mut u64) -> std::io::Result<()> {
        let quarantine = self.record.with_extension("");
        if !missing(&quarantine)? {
            if whole_directory_id(&quarantine)? != self.proof.directory_id {
                return Err(std::io::Error::other("cache ownership changed"));
            }
            polyclave_os::remove_tree(&quarantine, freed)?;
        }
        std::fs::remove_file(&self.record)
    }
}

/// Whether anything but directories is below `root`. Links are not followed.
/// Stops at the first one, and what cannot be read counts as one.
fn holds_a_file(root: &Path) -> bool {
    let mut pending = vec![root.to_path_buf()];
    while let Some(dir) = pending.pop() {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return true;
        };
        for entry in entries {
            match entry.and_then(|e| Ok((e.file_type()?, e.path()))) {
                Ok((kind, path)) if kind.is_dir() => pending.push(path),
                _ => return true,
            }
        }
    }
    false
}

impl CacheOwner {
    fn matches(&self, root: &Path) -> std::io::Result<bool> {
        use std::fs;
        if directory_id(root)? != self.directory_id {
            return Ok(false);
        }
        let mut entries = 0;
        for entry in fs::read_dir(root)? {
            let entry = entry?;
            let name = entry.file_name();
            let Some((len, digest)) = name
                .to_str()
                .filter(|name| cache_leaf(name))
                .and_then(|name| self.files.get(name))
            else {
                return Ok(false);
            };
            let meta = fs::symlink_metadata(entry.path())?;
            if !meta.is_file()
                || meta.len() != *len
                || format!("{:x}", Sha256::digest(fs::read(entry.path())?)) != *digest
            {
                return Ok(false);
            }
            entries += 1;
        }
        Ok(entries == self.files.len())
    }
}

pub(crate) struct SweptCache {
    record: PathBuf,
    proof: CacheOwner,
}

impl SweptCache {
    #[cfg(test)]
    pub(crate) fn claim(state: &Path, owner: &Path, path: &Path) -> Option<Self> {
        Self::try_claim(state, owner, path).ok().flatten()
    }

    /// Claim under the scheduling gate. The same private receipt locates an
    /// interrupted quarantine after restart; never scan by a public prefix.
    /// `Ok(None)` is nothing this host may remove; an error is a cache that
    /// could not be claimed.
    pub(crate) fn try_claim(
        state: &Path,
        owner: &Path,
        path: &Path,
    ) -> std::io::Result<Option<Self>> {
        match Self::claim_registered(state, owner, path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            claimed => claimed,
        }
    }

    fn claim_registered(state: &Path, owner: &Path, path: &Path) -> std::io::Result<Option<Self>> {
        use std::fs;
        let (path, record) = cache_record(state, path)?;
        if !fs::symlink_metadata(&record)?.is_file() {
            return Ok(None);
        }
        let Ok(proof) = serde_json::from_slice::<CacheOwner>(&fs::read(&record)?) else {
            return Ok(None);
        };
        if proof.path != path
            || proof.owner != canonical_real_path(owner)?
            || proof.owner_id != directory_id(&proof.owner)?
        {
            return Ok(None);
        }
        let quarantine = record.with_extension("quarantine");
        if !quarantine.try_exists()? {
            // A link or a file in its place is not the registered directory.
            if !fs::symlink_metadata(&path)?.is_dir() || !proof.matches(&path)? {
                return Ok(None);
            }
            fs::rename(&path, &quarantine)?;
        }
        Ok(Some(Self { record, proof }))
    }

    /// Registered without any file, so removing it frees nothing.
    pub(crate) fn holds_no_file(&self) -> bool {
        self.proof.files.is_empty()
    }

    /// No recursive deletion. Unknown entries or a changed directory, even
    /// after the rename, prevent cleanup rather than being treated as cache.
    pub(crate) fn remove(self) -> std::io::Result<u64> {
        use std::fs;
        let quarantine = self.record.with_extension("quarantine");
        if !self.proof.matches(&quarantine)? {
            return Err(std::io::Error::other("cache ownership changed"));
        }
        let mut bytes = 0;
        for (leaf, (len, _)) in &self.proof.files {
            fs::remove_file(quarantine.join(leaf))?;
            bytes += *len;
        }
        fs::remove_dir(quarantine)?;
        fs::remove_file(self.record)?;
        Ok(bytes)
    }
}

#[derive(Clone, Debug)]
pub struct Workspace {
    pub cwd: PathBuf,
    pub staging: PathBuf,
    pub branch: String,
}

impl MirrorManager {
    pub(crate) fn attempt_workspace(&self, a: &AttemptGit) -> Workspace {
        Workspace {
            cwd: self.root.join("worktrees").join(a.name()),
            staging: self.staging_path(a),
            branch: a.branch(),
        }
    }

    /// A standalone checkout has no shared writable Git metadata with either
    /// the owner's primary checkout or another Attempt.
    pub fn prepare_attempt(&self, a: &AttemptGit) -> Result<Workspace, GitError> {
        self.prepare_attempt_at(a, None)
    }

    /// A revision Attempt continues the previous Attempt's verified work instead
    /// of restarting from the Run's baseline. The Run's `base_sha` never moves,
    /// so the reviewed range still starts where it always did; only this
    /// Attempt's start commit differs.
    pub fn prepare_revision_attempt(
        &self,
        a: &AttemptGit,
        from: &str,
    ) -> Result<Workspace, GitError> {
        validate_oid(from)?;
        if a.number < 2 {
            return Err(GitError::Invalid("a revision needs an earlier Attempt"));
        }
        self.prepare_attempt_at(a, Some(from))
    }

    fn prepare_attempt_at(
        &self,
        a: &AttemptGit,
        from: Option<&str>,
    ) -> Result<Workspace, GitError> {
        self.with_run_scope(&a.run.id, || {
            self.with_repo(&a.run.repo, |repo| {
                self.validate_run(&a.run, repo)?;
                validate_attempt(a)?;
                let workspace = self.attempt_workspace(a);
                let Workspace {
                    cwd,
                    staging,
                    branch,
                } = &workspace;
                create_private_dir(staging)?;
                self.require(
                    staging,
                    ["init", "--bare", "--template="],
                    "init Attempt staging",
                )?;
                for key in ["receive.denyDeletes", "receive.denyNonFastForwards"] {
                    self.require(
                        staging,
                        ["config", "--local", key, "true"],
                        "set staging policy",
                    )?;
                }
                create_private_dir(cwd)?;
                self.require(cwd, ["init", "--template="], "init Attempt checkout")?;
                let base_ref = a.run.base_ref();
                self.fetch(
                    cwd,
                    &a.run.mirror,
                    &format!("{base_ref}:refs/polyclave/base"),
                )?;
                if self.oid(cwd, "refs/polyclave/base")? != a.run.base {
                    return Err(GitError::Invalid("checkout baseline differs from the Run"));
                }
                // A revision starts at the previous Attempt's verified SHA. It is
                // fetched by its own attempt ref, so the start commit must be
                // exactly what that ref serves - never a caller's loose SHA.
                let start = match from {
                    Some(from) => {
                        let mut matched = false;
                        for prev_no in (1..a.number).rev() {
                            let candidate = AttemptGit {
                                run: a.run.clone(),
                                number: prev_no,
                            };
                            let candidate_ref = candidate.full_ref();
                            if self
                                .fetch(
                                    cwd,
                                    &a.run.mirror,
                                    &format!("{candidate_ref}:refs/polyclave/revision"),
                                )
                                .is_ok()
                                && self.oid(cwd, "refs/polyclave/revision")? == from
                            {
                                matched = true;
                                break;
                            }
                        }
                        if !matched {
                            return Err(GitError::Invalid(
                                "no prior Attempt tip matches the revision base",
                            ));
                        }
                        let ancestor =
                            self.git(cwd, ["merge-base", "--is-ancestor", &a.run.base, from])?;
                        if ancestor.status.code() != Some(0) {
                            return Err(GitError::Invalid(
                                "the revision base is not descended from the Run baseline",
                            ));
                        }
                        from
                    }
                    None => &a.run.base,
                };
                self.require(
                    cwd,
                    ["checkout", "--no-recurse-submodules", "-b", branch, start],
                    if from.is_some() {
                        "checkout revision base"
                    } else {
                        "checkout immutable base"
                    },
                )?;
                let args = [
                    OsString::from("remote"),
                    "add".into(),
                    "polyclave-staging".into(),
                    staging.as_os_str().to_owned(),
                ];
                self.require(cwd, args, "set the writable staging destination")?;
                ensure_real(cwd)?;
                ensure_real(staging)?;
                // A reservation made by older code could have a Worker-writable
                // Git configuration. Only freshly prepared staging is brokered.
                create_private_dir(&self.commit_stage_dir(a))?;
                if let Err(e) = mark_worktree(&self.root, cwd, &a.run.id, a.number) {
                    // It stays until the user approves its removal.
                    eprintln!("worktree of {} not marked: {e}", a.name());
                }
                Ok(workspace)
            })
        })
    }
}

/// Manages disposable review worktrees detached at an exact `head_sha`.
pub struct WorktreeManager;

/// RAII guard for a detached review worktree that guarantees cleanup on drop.
pub struct DisposableReviewWorktree {
    mirror: PathBuf,
    git: PathBuf,
    parent_dir: PathBuf,
    worktree_dir: PathBuf,
}

impl DisposableReviewWorktree {
    pub fn path(&self) -> &Path {
        &self.worktree_dir
    }

    fn create(mirror: &Path, head_sha: &str) -> Result<Self, GitError> {
        ensure_real(mirror)?;
        validate_oid(head_sha)?;
        let mirror = canonical_real_path(mirror)?;
        let git = resolve_cli_binary(Path::new("git"))?;

        let commit_ref = format!("{head_sha}^{{commit}}");
        let resolved = run_git(&git, &mirror, ["rev-parse", "--verify", &commit_ref])?;
        if !resolved.status.success()
            || String::from_utf8_lossy(&resolved.stdout).trim() != head_sha
        {
            return Err(GitError::Invalid(
                "review head_sha does not resolve to a commit in mirror",
            ));
        }

        let parent_dir =
            std::env::temp_dir().join(format!("polyclave-review-{}", uuid::Uuid::new_v4()));
        create_private_dir(&parent_dir)?;
        let parent_dir = canonical_real_path(&parent_dir)?;
        let worktree_dir = parent_dir.join("wt");

        let guard = Self {
            mirror: mirror.clone(),
            git: git.clone(),
            parent_dir,
            worktree_dir: worktree_dir.clone(),
        };

        let wt_arg = worktree_dir.as_os_str();
        let add_args: [&OsStr; 4] = [
            OsStr::new("worktree"),
            OsStr::new("add"),
            OsStr::new("--detach"),
            wt_arg,
        ];
        let mut cmd_args = add_args.to_vec();
        cmd_args.push(OsStr::new(head_sha));
        let out = run_git(&git, &mirror, cmd_args)?;
        if !out.status.success() {
            return Err(GitError::Command("create disposable review worktree"));
        }

        let head = run_git(&git, &worktree_dir, ["rev-parse", "HEAD"])?;
        if !head.status.success() || String::from_utf8_lossy(&head.stdout).trim() != head_sha {
            return Err(GitError::Invalid(
                "disposable review worktree HEAD differs from head_sha",
            ));
        }

        Ok(guard)
    }
}

impl Drop for DisposableReviewWorktree {
    fn drop(&mut self) {
        let _ = run_git(
            &self.git,
            &self.mirror,
            [
                OsStr::new("worktree"),
                OsStr::new("remove"),
                OsStr::new("--force"),
                self.worktree_dir.as_os_str(),
            ],
        );
        let _ = run_git(&self.git, &self.mirror, ["worktree", "prune"]);
        let _ = std::fs::remove_dir_all(&self.parent_dir);
    }
}

impl WorktreeManager {
    /// Creates a detached worktree at exact `head_sha`, runs `f`, and guarantees
    /// worktree removal on exit, error, or panic.
    pub fn with_disposable_review_worktree<T, F>(
        mirror: &Path,
        head_sha: &str,
        f: F,
    ) -> Result<T, GitError>
    where
        F: FnOnce(&Path) -> Result<T, GitError>,
    {
        let wt = DisposableReviewWorktree::create(mirror, head_sha)?;
        f(wt.path())
    }

    /// Async variant of [`Self::with_disposable_review_worktree`].
    pub async fn with_disposable_review_worktree_async<T, Fut, F>(
        mirror: &Path,
        head_sha: &str,
        f: F,
    ) -> Result<T, GitError>
    where
        F: FnOnce(PathBuf) -> Fut,
        Fut: std::future::Future<Output = Result<T, GitError>>,
    {
        let wt = DisposableReviewWorktree::create(mirror, head_sha)?;
        f(wt.path().to_path_buf()).await
    }
}

fn run_git<I, S>(git: &Path, dir: &Path, args: I) -> Result<Output, GitError>
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    let mut cmd = Command::new(git);
    for (key, _) in std::env::vars_os() {
        if key
            .to_string_lossy()
            .to_ascii_uppercase()
            .starts_with("GIT_")
        {
            cmd.env_remove(key);
        }
    }
    cmd.env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_ALLOW_PROTOCOL", "file")
        .env("GIT_NO_LAZY_FETCH", "1")
        .env("GIT_NO_REPLACE_OBJECTS", "1")
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .arg("-C")
        .arg(dir)
        .args(args);
    Ok(cmd.output()?)
}

#[cfg(test)]
mod cache_sweep_tests {
    use super::*;
    use std::fs;

    fn build_fixture() -> (tempfile::TempDir, PathBuf, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let state = canonical_real_path(dir.path()).unwrap();
        let worktree = state.join("worktrees/r1-a1");
        fs::create_dir_all(&worktree).unwrap();
        (dir, state, worktree)
    }

    fn build_target(state: &Path, worktree: &Path) -> PathBuf {
        polyclave_adapters::attempt_build_target(state, worktree).unwrap()
    }

    #[test]
    fn turns_share_one_attempt_build_directory_and_attempts_do_not() {
        let (_dir, state, first) = build_fixture();
        let second = state.join("worktrees/r1-a2");
        fs::create_dir(&second).unwrap();
        prepare_attempt_build(&state, &first, "r1", 1, "boot").unwrap();
        let target = build_target(&state, &first);
        fs::write(target.join("artifact"), b"built").unwrap();

        prepare_attempt_build(&state, &first, "r1", 1, "boot").unwrap();
        assert_eq!(fs::read(target.join("artifact")).unwrap(), b"built");

        prepare_attempt_build(&state, &second, "r1", 2, "boot").unwrap();
        let other = build_target(&state, &second);
        assert_ne!(target, other);
        assert!(!other.join("artifact").exists());

        // `cargo clean` removes the whole target directory.
        fs::remove_dir_all(&target).unwrap();
        prepare_attempt_build(&state, &first, "r1", 1, "boot").unwrap();
        assert!(target.is_dir());
    }

    #[test]
    fn attempt_build_directory_is_never_adopted_or_replaced() {
        let (_dir, state, worktree) = build_fixture();
        let target = build_target(&state, &worktree);
        let root = target.parent().unwrap().to_path_buf();
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join("only-copy"), b"keep").unwrap();
        assert!(prepare_attempt_build(&state, &worktree, "r1", 1, "boot").is_err());
        assert_eq!(fs::read(root.join("only-copy")).unwrap(), b"keep");
        assert!(!target.exists());

        // An empty leftover of an interrupted creation does not wedge the Attempt.
        fs::remove_file(root.join("only-copy")).unwrap();
        prepare_attempt_build(&state, &worktree, "r1", 1, "boot").unwrap();

        // The receipt names one Attempt.
        assert!(prepare_attempt_build(&state, &worktree, "r1", 2, "boot").is_err());

        fs::rename(&root, state.join("original")).unwrap();
        fs::create_dir(&root).unwrap();
        assert!(prepare_attempt_build(&state, &worktree, "r1", 1, "boot").is_err());
        assert!(!target.exists());
    }

    #[cfg(unix)]
    #[test]
    fn a_link_in_place_of_the_build_directory_is_refused() {
        let (_dir, state, worktree) = build_fixture();
        prepare_attempt_build(&state, &worktree, "r1", 1, "boot").unwrap();
        let target = build_target(&state, &worktree);
        fs::remove_dir(&target).unwrap();
        std::os::unix::fs::symlink(&worktree, &target).unwrap();
        assert!(prepare_attempt_build(&state, &worktree, "r1", 1, "boot").is_err());
        assert!(target.is_symlink());
    }

    #[test]
    fn a_failed_registration_leaves_no_directory() {
        let (_dir, state, worktree) = build_fixture();
        fs::write(state.join("cache-owners"), b"not a directory").unwrap();
        assert!(prepare_attempt_build(&state, &worktree, "r1", 1, "boot").is_err());
        assert!(!build_target(&state, &worktree).exists());
    }

    #[test]
    fn the_exact_content_sweep_never_claims_a_whole_directory_receipt() {
        let (_dir, state, worktree) = build_fixture();
        prepare_attempt_build(&state, &worktree, "r1", 1, "boot").unwrap();
        let target = build_target(&state, &worktree);
        let root = target.parent().unwrap();
        for path in [root, &target] {
            assert!(SweptCache::claim(&state, &worktree, path).is_none());
        }
        assert!(target.is_dir());
    }

    #[test]
    fn idle_worktree_removes_only_root_build_caches() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("work");
        fs::create_dir_all(root.join("fixtures/dist")).unwrap();
        fs::write(root.join("fixtures/dist/data"), b"data").unwrap();
        fs::write(root.join("source"), b"source").unwrap();
        let mut bytes = 0;
        for name in ["target", "node_modules", "dist"] {
            let path = root.join(name);
            create_build_cache(dir.path(), &root, &path, &[("data", b"data")]).unwrap();
            bytes += SweptCache::claim(dir.path(), &root, &path)
                .unwrap()
                .remove()
                .unwrap();
            assert!(!path.exists());
        }
        assert_eq!(bytes, 12);
        assert!(root.join("fixtures/dist/data").exists());
        assert!(root.join("source").exists());
    }

    #[test]
    fn renamed_and_leftover_caches_are_removed() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("work");
        fs::create_dir_all(root.join(".polyclave-swept-dist-1")).unwrap();
        fs::write(root.join(".polyclave-swept-dist-1/data"), b"user").unwrap();
        let mut bytes = 0;
        for (name, data) in [("dist", b"old"), ("target", b"new")] {
            let path = root.join(name);
            create_build_cache(dir.path(), &root, &path, &[("data", data)]).unwrap();
            drop(SweptCache::claim(dir.path(), &root, &path).unwrap());
            assert!(!path.exists());
            // Reconstruct ownership exclusively from durable evidence.
            bytes += SweptCache::claim(dir.path(), &root, &path)
                .unwrap()
                .remove()
                .unwrap();
        }
        assert_eq!(bytes, 6);
        assert_eq!(
            fs::read(root.join(".polyclave-swept-dist-1/data")).unwrap(),
            b"user"
        );
        assert_eq!(
            fs::read_dir(dir.path().join("cache-owners"))
                .unwrap()
                .count(),
            0
        );
    }

    #[cfg(unix)]
    #[test]
    fn cache_symlinks_do_not_delete_their_targets() {
        use std::os::unix::fs::symlink;
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("worktree");
        let external = dir.path().join("external");
        fs::create_dir_all(&root).unwrap();
        fs::create_dir_all(&external).unwrap();
        fs::write(external.join("keep"), b"safe").unwrap();
        create_build_cache(dir.path(), &root, &root.join("target"), &[]).unwrap();
        symlink(&external, root.join("target/link")).unwrap();
        symlink(&external, root.join("node_modules")).unwrap();
        for name in ["target", "node_modules"] {
            assert!(SweptCache::claim(dir.path(), &root, &root.join(name)).is_none());
        }
        assert_eq!(fs::read(external.join("keep")).unwrap(), b"safe");
        assert!(root.join("target/link").is_symlink());
        assert!(root.join("node_modules").is_symlink());
    }

    #[test]
    fn replacement_wrong_owner_and_unknown_content_survive() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("r1-a1");
        let other = dir.path().join("r2-a1");
        let path = root.join("target");
        fs::create_dir(&root).unwrap();
        fs::create_dir(&other).unwrap();
        create_build_cache(dir.path(), &root, &path, &[("data", b"old")]).unwrap();
        assert!(SweptCache::claim(dir.path(), &other, &path).is_none());
        fs::write(path.join("data"), b"new").unwrap();
        assert!(SweptCache::claim(dir.path(), &root, &path).is_none());
        fs::rename(&path, root.join("original")).unwrap();
        fs::create_dir(&path).unwrap();
        fs::write(path.join("data"), b"old").unwrap();
        assert!(SweptCache::claim(dir.path(), &root, &path).is_none());
        assert_eq!(fs::read(path.join("data")).unwrap(), b"old");
        assert_eq!(fs::read(root.join("original/data")).unwrap(), b"new");
    }
}
