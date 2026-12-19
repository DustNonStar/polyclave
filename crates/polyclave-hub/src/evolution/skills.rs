//! Teach-Once projections. The daemon is the sole publisher; the SQLite writer
//! only records intent and activation, and never waits on filesystem operations.
use super::sanitize_skill_dir_name;
use polyclave_os::{canonical_real_path, create_private_dir, write_private_file};
use polyclave_proto::{LocalSkillDto, Vendor};
use polyclave_store::stage4::{SkillChange, SkillPlan};
use polyclave_store::{Error, Result, Store};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::fs;
use std::io::{ErrorKind, Read};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

static PUBLISH: Mutex<()> = Mutex::new(());
const VENDORS: [(Vendor, &str); 4] = [
    (Vendor::Codex, "codex"),
    (Vendor::Claude, "claude"),
    (Vendor::Agy, "agy"),
    (Vendor::Dsh, "dsh"),
];

fn render(skill: &LocalSkillDto, dir: &str) -> String {
    // Bind bytes to the exact ledger row, not merely a predictable version.
    format!(
        "---\nname: {dir}\ndescription: {}\nversion: {}\nmetadata:\n  polyclave-id: {}\n---\n\n{}\n",
        skill.description.replace('\n', " "), skill.version, skill.id, skill.body_md
    )
}

fn linked(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        // Also reject junctions and other reparse points.
        if meta.file_attributes() & 0x400 != 0 {
            return true;
        }
    }
    meta.file_type().is_symlink()
}

fn file_label(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string())
}

fn staging_conflict_message(vendor: &str, dir: &str, tmp: &Path, reason: &str) -> String {
    format!(
        "Skill staging conflict for {vendor}/skills/{dir}/{}: {reason}",
        file_label(tmp)
    )
}

fn staging_conflict(vendor: &str, dir: &str, tmp: &Path, reason: &str) -> Error {
    Error::Refused(staging_conflict_message(vendor, dir, tmp, reason))
}

fn destination_conflict(rel: &str, reason: &str) -> Error {
    Error::Refused(format!(
        "Skill destination {rel} is not an unchanged host-managed file: {reason}"
    ))
}

fn unavailable(_: std::io::Error) -> Error {
    Error::Refused("Skill destination unavailable".into())
}

enum StagingState {
    Absent,
    /// Interrupted write by this host: unlinked regular file whose bytes are a
    /// strict prefix of the expected text.
    IncompletePrefix,
    /// Full staged file matching expected text (removable only on recovery).
    CompleteMatch,
    /// Foreign or unsafe leftover; must never be deleted.
    Conflict(&'static str),
}

fn is_single_link(meta: &fs::Metadata) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        meta.nlink() == 1
    }
    #[cfg(not(unix))]
    {
        let _ = meta;
        true
    }
}

fn is_expected_complete_staging(tmp_meta: &fs::Metadata, path: &Path) -> bool {
    if is_single_link(tmp_meta) {
        return true;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if let Ok(path_meta) = fs::symlink_metadata(path) {
            if !linked(&path_meta)
                && path_meta.is_file()
                && tmp_meta.dev() == path_meta.dev()
                && tmp_meta.ino() == path_meta.ino()
            {
                return true;
            }
        }
    }
    #[cfg(not(unix))]
    let _ = path;
    false
}

fn classify_staging(
    tmp: &Path,
    destination: &Path,
    expected: &str,
    allow_complete: bool,
) -> Result<StagingState> {
    let meta = match fs::symlink_metadata(tmp) {
        Ok(m) => m,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(StagingState::Absent),
        Err(e) => return Err(unavailable(e)),
    };
    if linked(&meta) {
        return Ok(StagingState::Conflict("is a symlink or reparse point"));
    }
    if !meta.is_file() {
        return Ok(StagingState::Conflict("is not a regular file"));
    }
    let expected_bytes = expected.as_bytes();
    let expected_len = expected_bytes.len() as u64;
    let len = meta.len();
    if len > expected_len {
        return Ok(StagingState::Conflict("is longer than expected Skill text"));
    }
    if len == expected_len {
        if !allow_complete {
            return Ok(StagingState::Conflict(
                "unexpected complete staging file exists",
            ));
        }
        if !is_expected_complete_staging(&meta, destination) {
            return Ok(StagingState::Conflict("is a hard-linked file"));
        }
    } else if !is_single_link(&meta) {
        return Ok(StagingState::Conflict("is a hard-linked file"));
    }
    let mut got = Vec::with_capacity(len as usize);
    fs::File::open(tmp)
        .map_err(unavailable)?
        .take(len + 1)
        .read_to_end(&mut got)
        .map_err(unavailable)?;
    if got.len() as u64 != len {
        return Ok(StagingState::Conflict("changed while inspecting"));
    }
    if got.len() < expected_bytes.len() {
        if expected_bytes.starts_with(&got) {
            Ok(StagingState::IncompletePrefix)
        } else {
            Ok(StagingState::Conflict(
                "bytes do not match expected Skill text",
            ))
        }
    } else if got == expected_bytes {
        Ok(StagingState::CompleteMatch)
    } else {
        Ok(StagingState::Conflict(
            "bytes do not match expected Skill text",
        ))
    }
}

#[cfg(test)]
struct StagingWriteFault {
    vendor: &'static str,
    prefix_len: usize,
    crash: bool,
    fired: bool,
}

#[cfg(test)]
std::thread_local! {
    static STAGING_WRITE_FAULT: std::cell::RefCell<Option<StagingWriteFault>> =
        const { std::cell::RefCell::new(None) };
}

#[cfg(test)]
fn take_staging_write_fault(vendor: &'static str, tmp: &Path, bytes: &[u8]) -> Option<Result<()>> {
    STAGING_WRITE_FAULT.with(|slot| {
        let mut guard = slot.borrow_mut();
        let fault = guard.as_mut()?;
        if fault.vendor != vendor || fault.fired {
            return None;
        }
        fault.fired = true;
        let cut = fault.prefix_len.min(bytes.len().saturating_sub(1));
        if let Err(e) = write_private_file(tmp, &bytes[..cut]) {
            return Some(Err(unavailable(e)));
        }
        Some(Err(unavailable(std::io::Error::new(
            ErrorKind::Interrupted,
            "injected staging write interruption",
        ))))
    })
}

#[cfg(test)]
fn fault_crashed() -> bool {
    STAGING_WRITE_FAULT.with(|slot| slot.borrow().as_ref().is_some_and(|f| f.fired && f.crash))
}

struct Projection<'a> {
    state: &'a Path,
    vendor: &'static str,
    dir: &'a str,
    before: Option<&'a str>,
    after: Option<&'a str>,
}

fn staging_path(path: &Path, text: &str) -> PathBuf {
    path.with_file_name(format!(".polyclave-{:x}.tmp", Sha256::digest(text)))
}

impl Projection<'_> {
    fn staging_texts(&self) -> impl Iterator<Item = &str> {
        let second = self.after.filter(|a| Some(*a) != self.before);
        self.before.into_iter().chain(second)
    }

    fn dest_rel(&self) -> String {
        format!(
            "isolated-homes/{}/skills/{}/SKILL.md",
            self.vendor, self.dir
        )
    }

    // Recovery may find both names for the same fully staged file if the
    // process died between link and unlink. A regular, unlinked strict-prefix
    // file is an interrupted write by this host and may be removed on both
    // recovery and the next publication. Never sweep by filename prefix.
    fn check_staging(&self, retry: bool) -> Result<()> {
        let Some(path) = self.destination(false)? else {
            return Ok(());
        };
        for text in self.staging_texts() {
            let tmp = staging_path(&path, text);
            match classify_staging(&tmp, &path, text, retry)? {
                StagingState::Absent => {}
                StagingState::IncompletePrefix | StagingState::CompleteMatch => {
                    fs::remove_file(&tmp).map_err(unavailable)?;
                }
                StagingState::Conflict(reason) => {
                    return Err(staging_conflict(self.vendor, self.dir, &tmp, reason));
                }
            }
        }
        Ok(())
    }

    fn check_staging_readonly(&self, allow_complete: bool, conflicts: &mut Vec<String>) {
        let path = match self.destination(false) {
            Ok(Some(path)) => path,
            Ok(None) => return,
            Err(err) => {
                let msg = err.to_string();
                if !conflicts.contains(&msg) {
                    conflicts.push(msg);
                }
                return;
            }
        };
        for text in self.staging_texts() {
            let tmp = staging_path(&path, text);
            match classify_staging(&tmp, &path, text, allow_complete) {
                Ok(
                    StagingState::Absent
                    | StagingState::IncompletePrefix
                    | StagingState::CompleteMatch,
                ) => {}
                Ok(StagingState::Conflict(reason)) => {
                    let msg = staging_conflict_message(self.vendor, self.dir, &tmp, reason);
                    if !conflicts.contains(&msg) {
                        conflicts.push(msg);
                    }
                }
                Err(err) => {
                    let msg = err.to_string();
                    if !conflicts.contains(&msg) {
                        conflicts.push(msg);
                    }
                }
            }
        }
    }

    fn write_staging(&self, path: &Path, tmp: &Path, text: &str, retry: bool) -> Result<()> {
        match classify_staging(tmp, path, text, retry)? {
            StagingState::Absent => {}
            StagingState::IncompletePrefix | StagingState::CompleteMatch => {
                fs::remove_file(tmp).map_err(unavailable)?;
            }
            StagingState::Conflict(reason) => {
                return Err(staging_conflict(self.vendor, self.dir, tmp, reason));
            }
        }
        #[cfg(test)]
        if let Some(result) = take_staging_write_fault(self.vendor, tmp, text.as_bytes()) {
            return result;
        }
        write_private_file(tmp, text.as_bytes()).map_err(unavailable)
    }

    fn destination(&self, create: bool) -> Result<Option<PathBuf>> {
        let root = canonical_real_path(self.state).map_err(unavailable)?;
        let mut parent = root.clone();
        let mut rel = String::new();
        for segment in ["isolated-homes", self.vendor, "skills", self.dir] {
            if !rel.is_empty() {
                rel.push('/');
            }
            rel.push_str(segment);
            parent.push(segment);
            if create {
                match create_private_dir(&parent) {
                    Ok(()) => {}
                    Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
                    Err(e) => return Err(unavailable(e)),
                }
            }
            match fs::symlink_metadata(&parent) {
                Ok(m) if !linked(&m) && m.is_dir() => {}
                Ok(_) => return Err(destination_conflict(&rel, "expected a regular directory")),
                Err(e) if !create && e.kind() == ErrorKind::NotFound => return Ok(None),
                Err(e) => return Err(unavailable(e)),
            }
        }
        let real = canonical_real_path(&parent).map_err(unavailable)?;
        if !real.starts_with(root.join("isolated-homes")) {
            return Err(destination_conflict(
                &rel,
                "escapes isolated-homes directory",
            ));
        }
        Ok(Some(real.join("SKILL.md")))
    }

    // Unowned paths are conflicts without even opening them. Read no more than
    // the length of the two known versions. No wildcard cleanup, ever.
    fn inspect(&self, allow_target: bool) -> Result<Option<&str>> {
        let Some(path) = self.destination(false)? else {
            return Ok(None);
        };
        let meta = match fs::symlink_metadata(&path) {
            Ok(m) => m,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(unavailable(e)),
        };
        if linked(&meta) || !meta.is_file() {
            return Err(destination_conflict(
                &self.dest_rel(),
                "is a link or non-regular file",
            ));
        }
        if !is_single_link(&meta) {
            return Err(destination_conflict(
                &self.dest_rel(),
                "is a hard-linked file",
            ));
        }
        let mut expected = [self.before, self.after.filter(|_| allow_target)]
            .into_iter()
            .flatten()
            .filter(|v| v.len() as u64 == meta.len())
            .peekable();
        expected
            .peek()
            .ok_or_else(|| destination_conflict(&self.dest_rel(), "contents differ"))?;
        let mut got = Vec::new();
        fs::File::open(path)
            .map_err(unavailable)?
            .take(meta.len() + 1)
            .read_to_end(&mut got)
            .map_err(unavailable)?;
        expected
            .find(|s| s.as_bytes() == got)
            .map(Some)
            .ok_or_else(|| destination_conflict(&self.dest_rel(), "contents differ"))
    }

    fn publish(&self, restoring: bool, retry: bool) -> Result<()> {
        let desired = if restoring { self.before } else { self.after };
        let observed = self.inspect(restoring || retry)?;
        if observed == desired {
            return Ok(());
        }
        let path = self
            .destination(desired.is_some())?
            .ok_or_else(|| destination_conflict(&self.dest_rel(), "destination disappeared"))?;
        if let Some(text) = desired {
            let tmp = staging_path(&path, text);
            self.write_staging(&path, &tmp, text, retry)?;
            let result = (|| {
                if self.inspect(restoring || retry)? != observed {
                    return Err(destination_conflict(
                        &self.dest_rel(),
                        "changed during publication",
                    ));
                }
                if observed.is_some() {
                    fs::rename(&tmp, &path).map_err(unavailable)?;
                } else {
                    // Link is an atomic create-if-absent, unlike rename.
                    fs::hard_link(&tmp, &path).map_err(unavailable)?;
                }
                Ok(())
            })();
            if observed.is_none() || result.is_err() {
                fs::remove_file(&tmp).map_err(unavailable)?;
            }
            result?;
        } else {
            if self.inspect(restoring || retry)? != observed {
                return Err(destination_conflict(
                    &self.dest_rel(),
                    "changed during removal",
                ));
            }
            fs::remove_file(&path).map_err(unavailable)?;
        }
        #[cfg(unix)]
        fs::File::open(
            path.parent().ok_or_else(|| {
                destination_conflict(&self.dest_rel(), "missing parent directory")
            })?,
        )
        .and_then(|f| f.sync_all())
        .map_err(unavailable)?;
        Ok(())
    }
}

fn projections<T>(
    state: &Path,
    plan: &SkillPlan,
    f: impl FnOnce(&[Projection<'_>]) -> Result<T>,
) -> Result<T> {
    let dir = sanitize_skill_dir_name(&plan.target.name)
        .map_err(|_| Error::Invalid("invalid skill name"))?;
    let previous = plan.current.as_ref().filter(|_| plan.managed);
    let before = previous.map(|s| render(s, &dir));
    let after = render(&plan.target, &dir);
    let files: Vec<_> = VENDORS
        .into_iter()
        .filter_map(|(v, vendor)| {
            let before = before
                .as_deref()
                .filter(|_| previous.is_some_and(|s| s.synced_vendors.contains(&v)));
            let after = plan
                .target
                .synced_vendors
                .contains(&v)
                .then_some(after.as_str());
            (before.is_some() || after.is_some()).then_some(Projection {
                state,
                vendor,
                dir: &dir,
                before,
                after,
            })
        })
        .collect();
    f(&files)
}

/// Only the old version is enabled until *every* projection succeeds. Failure
/// compensates already-published paths and leaves an inactive, resumable intent.
/// After process death the exact old/new bytes distinguish intermediate states.
pub fn sync_skill_to_isolated_homes(
    store: &Store,
    state: &Path,
    change: SkillChange,
) -> Result<(LocalSkillDto, usize)> {
    let _guard = PUBLISH.lock().map_err(|_| Error::Closed)?;
    let change = match change {
        SkillChange::Save(mut input) => {
            if input
                .synced_vendors
                .iter()
                .any(|v| !VENDORS.iter().any(|(known, _)| known == v))
            {
                return Err(Error::Invalid("unsupported Skill vendor"));
            }
            input.synced_vendors = VENDORS
                .into_iter()
                .map(|(v, _)| v)
                .filter(|v| input.synced_vendors.contains(v))
                .collect();
            SkillChange::Save(input)
        }
        other => other,
    };
    let plan = store.prepare_local_skill(change, |plan| {
        let dir = sanitize_skill_dir_name(&plan.target.name)
            .map_err(|_| Error::Invalid("invalid skill name"))?;
        if store.list_local_skills()?.iter().any(|s| {
            s.name != plan.target.name
                && sanitize_skill_dir_name(&s.name).is_ok_and(|other| other == dir)
        }) {
            return Err(Error::Refused(
                "Another skill uses this directory name".into(),
            ));
        }
        projections(state, plan, |files| {
            for file in files {
                file.check_staging(plan.retry)?;
                file.inspect(plan.retry)?;
            }
            Ok(())
        })
    })?;
    publish_plan(store, state, &plan)
}

fn publish_plan(store: &Store, state: &Path, plan: &SkillPlan) -> Result<(LocalSkillDto, usize)> {
    projections(state, plan, |files| {
        let result = (|| {
            for file in files {
                file.publish(false, plan.retry)?;
            }
            for file in files {
                if file.inspect(true)? != file.after {
                    return Err(destination_conflict(
                        &file.dest_rel(),
                        "verification failed after publication",
                    ));
                }
            }
            store.finish_local_skill(plan)
        })();
        match result {
            Ok(dto) => Ok((dto, files.iter().filter(|p| p.after.is_some()).count())),
            Err(err) => {
                #[cfg(test)]
                if fault_crashed() {
                    return Err(err);
                }
                // A new user edit blocks compensation too. Keep the journal;
                // never make a conflict disappear by overwriting the user's file.
                for file in files.iter().rev() {
                    let _ = file.publish(true, true);
                }
                Err(match err {
                    Error::Refused(msg) => Error::Refused(format!(
                        "Skill synchronization pending; retry this version ({msg})"
                    )),
                    _ => Error::Refused("Skill synchronization pending; retry this version".into()),
                })
            }
        }
    })
}

/// GET stays read-only. A pending target's requested vendors must not be
/// mistaken for proof of activation, particularly after an interrupted write.
pub fn local_skill_statuses(store: &Store, state: &Path) -> Result<Vec<Value>> {
    let _guard = PUBLISH.lock().map_err(|_| Error::Closed)?;
    let pending = store.pending_local_skills()?;
    let mut rows = Vec::new();
    for skill in store.list_local_skills()? {
        let mut row = json!(skill);
        let waiting = pending.contains(&skill.id);
        row["sync_pending"] = json!(waiting);
        let mut conflicts = Vec::new();
        if waiting {
            let plan = store.pending_skill_plan(skill.id)?;
            row["effective_versions"] = projections(state, &plan, |files| {
                let mut versions = json!({});
                for file in files {
                    file.check_staging_readonly(true, &mut conflicts);
                    let version = match file.inspect(true) {
                        Ok(Some(text)) if Some(text) == file.after => Some(plan.target.version),
                        Ok(Some(_)) => plan.current.as_ref().map(|s| s.version),
                        Ok(None) => None,
                        Err(err) => {
                            let msg = err.to_string();
                            if !conflicts.contains(&msg) {
                                conflicts.push(msg);
                            }
                            None
                        }
                    };
                    versions[file.vendor] = json!(version);
                }
                Ok(versions)
            })?;
        } else if skill.enabled {
            let dir = sanitize_skill_dir_name(&skill.name)
                .map_err(|_| Error::Invalid("invalid skill name"))?;
            let text = render(&skill, &dir);
            for (v, vendor) in VENDORS {
                if !skill.synced_vendors.contains(&v) {
                    continue;
                }
                let file = Projection {
                    state,
                    vendor,
                    dir: &dir,
                    before: None,
                    after: Some(&text),
                };
                file.check_staging_readonly(false, &mut conflicts);
            }
        }
        if !conflicts.is_empty() {
            row["sync_conflicts"] = json!(conflicts);
        }
        rows.push(row);
    }
    Ok(rows)
}

pub fn resume_pending_skills(store: &Store, state: &Path) -> Result<()> {
    for id in store.pending_local_skills()? {
        // One unavailable destination must not block other skills or the host.
        let _ = sync_skill_to_isolated_homes(store, state, SkillChange::Resume(id));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use polyclave_store::stage4::NewLocalSkill;

    fn save(body: &str, vendors: &[Vendor]) -> SkillChange {
        SkillChange::Save(NewLocalSkill {
            name: "Trial skill".into(),
            description: "Fixture".into(),
            body_md: body.into(),
            synced_vendors: vendors.to_vec(),
        })
    }

    fn path(state: &Path, vendor: &str) -> PathBuf {
        state
            .join("isolated-homes")
            .join(vendor)
            .join("skills/trial-skill/SKILL.md")
    }

    fn active(store: &Store) -> LocalSkillDto {
        let mut rows = store
            .list_local_skills()
            .unwrap()
            .into_iter()
            .filter(|s| s.enabled);
        let only = rows.next().unwrap();
        assert!(rows.next().is_none());
        only
    }

    #[test]
    fn file_failure_after_intent_restores_published_vendor_and_retries_on_restart() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path();
        let store = Store::open(state.join("db")).unwrap();
        let first = sync_skill_to_isolated_homes(&store, state, save("before", &[Vendor::Codex]))
            .unwrap()
            .0;
        let codex = path(state, "codex");
        let before = fs::read(&codex).unwrap();
        let plan = store
            .prepare_local_skill(save("after", &[Vendor::Codex, Vendor::Claude]), |_| Ok(()))
            .unwrap();
        // A destination becomes unavailable after the intent commits.
        let blocked = state.join("isolated-homes/claude");
        fs::write(&blocked, "personal").unwrap();
        assert!(publish_plan(&store, state, &plan).is_err());
        assert_eq!(active(&store), first);
        assert_eq!(
            store.pending_local_skills().unwrap(),
            std::slice::from_ref(&plan.target.id)
        );
        assert_eq!(fs::read(&codex).unwrap(), before);
        assert_eq!(fs::read_to_string(&blocked).unwrap(), "personal");
        drop(store);
        let store = Store::open(state.join("db")).unwrap();
        resume_pending_skills(&store, state).unwrap();
        assert_eq!(active(&store), first);
        assert_eq!(fs::read_to_string(&blocked).unwrap(), "personal");
        fs::rename(&blocked, state.join("preserved")).unwrap();
        resume_pending_skills(&store, state).unwrap();
        assert_eq!(active(&store).id, plan.target.id);
        assert_eq!(
            fs::read(&codex).unwrap(),
            fs::read(path(state, "claude")).unwrap()
        );
        assert!(store.pending_local_skills().unwrap().is_empty());
    }

    #[test]
    fn activation_failure_restores_removed_created_and_replaced_files_then_converges() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path();
        let store = Store::open(state.join("db")).unwrap();
        let first = sync_skill_to_isolated_homes(
            &store,
            state,
            save("before", &[Vendor::Codex, Vendor::Claude]),
        )
        .unwrap()
        .0;
        let before = fs::read(path(state, "codex")).unwrap();
        store
            .write(|db| {
                db.execute_batch(
                    "CREATE TRIGGER reject_activation BEFORE UPDATE OF enabled ON local_skills
                WHEN new.enabled=1 BEGIN SELECT raise(ABORT, 'fixture activation failure'); END;",
                )?;
                Ok(())
            })
            .unwrap();
        let update = || save("after", &[Vendor::Codex, Vendor::Dsh]);
        assert!(sync_skill_to_isolated_homes(&store, state, update()).is_err());
        assert_eq!(active(&store), first);
        assert_eq!(fs::read(path(state, "codex")).unwrap(), before);
        assert_eq!(fs::read(path(state, "claude")).unwrap(), before);
        assert!(!path(state, "dsh").exists());
        let pending = store.pending_local_skills().unwrap();
        assert_eq!(pending.len(), 1);
        let rows = local_skill_statuses(&store, state).unwrap();
        assert_eq!(rows[0]["sync_pending"], true);
        assert_eq!(
            rows[0]["effective_versions"],
            json!({"codex":1,"claude":1,"dsh":null})
        );
        assert_eq!(rows[1]["enabled"], true);
        assert_eq!(store.pending_local_skills().unwrap(), pending);
        store
            .write(|db| {
                db.execute_batch("DROP TRIGGER reject_activation;")?;
                Ok(())
            })
            .unwrap();
        let next = sync_skill_to_isolated_homes(&store, state, update())
            .unwrap()
            .0;
        assert_eq!(next.id, pending[0]);
        assert_eq!(active(&store), next);
        assert!(!path(state, "claude").exists());
        assert_eq!(
            fs::read(path(state, "codex")).unwrap(),
            fs::read(path(state, "dsh")).unwrap()
        );
        assert_eq!(store.list_local_skills().unwrap().len(), 2);
    }

    #[test]
    fn interrupted_publication_repairs_only_missing_work_and_repeated_save_is_idempotent() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path();
        let store = Store::open(state.join("db")).unwrap();
        let input = || save("body", &[Vendor::Codex, Vendor::Claude]);
        let plan = store.prepare_local_skill(input(), |_| Ok(())).unwrap();
        projections(state, &plan, |files| files[0].publish(false, false)).unwrap();
        let codex = path(state, "codex");
        let before = fs::metadata(&codex).unwrap().modified().unwrap();
        // Reconstitute the exact publication boundary before staging unlink.
        let stage = staging_path(&codex, &fs::read_to_string(&codex).unwrap());
        fs::hard_link(&codex, &stage).unwrap();
        let user = codex.with_file_name(".polyclave-personal.tmp");
        fs::write(&user, "untouched").unwrap();
        drop(store);
        let store = Store::open(state.join("db")).unwrap();
        resume_pending_skills(&store, state).unwrap();
        assert_eq!(active(&store).id, plan.target.id);
        let claude = path(state, "claude");
        assert!(!stage.exists());
        assert_eq!(fs::read_to_string(user).unwrap(), "untouched");
        assert_eq!(fs::read(&codex).unwrap(), fs::read(&claude).unwrap());
        fs::remove_file(&claude).unwrap();
        let repaired = sync_skill_to_isolated_homes(&store, state, input())
            .unwrap()
            .0;
        assert_eq!(repaired.id, plan.target.id);
        assert_eq!(fs::metadata(&codex).unwrap().modified().unwrap(), before);
        assert_eq!(fs::read(&codex).unwrap(), fs::read(&claude).unwrap());
        assert_eq!(store.list_local_skills().unwrap().len(), 1);
    }

    #[test]
    fn rollback_then_save_keeps_active_parent_and_monotone_versions() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path();
        let store = Store::open(state.join("db")).unwrap();
        let sync = |op| sync_skill_to_isolated_homes(&store, state, op).unwrap().0;
        let first = sync(save("one", &[Vendor::Codex]));
        let second = sync(save("two", &[Vendor::Claude]));
        assert!(!path(state, "codex").exists());
        assert_eq!(sync(SkillChange::Rollback(second.id.clone())), first);
        assert_eq!(sync(SkillChange::Rollback(second.id)), first);
        let third = sync(save("none", &[]));
        assert!(!path(state, "codex").exists());
        assert!(!path(state, "claude").exists());
        assert_eq!(third.version, 3);
        assert_eq!(third.supersedes_id.as_ref(), Some(&first.id));
        assert_eq!(sync(SkillChange::Rollback(third.id)), first);
        assert_eq!(
            fs::read_to_string(path(state, "codex")).unwrap(),
            render(&first, "trial-skill")
        );
        assert!(!path(state, "claude").exists());
    }

    #[test]
    fn preflight_refuses_user_file_and_normalized_name_collision_before_any_write() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path();
        let store = Store::open(state.join("db")).unwrap();
        let claude = path(state, "claude");
        fs::create_dir_all(claude.parent().unwrap()).unwrap();
        fs::write(&claude, "personal").unwrap();
        assert!(sync_skill_to_isolated_homes(
            &store,
            state,
            save("one", &[Vendor::Codex, Vendor::Claude])
        )
        .is_err());
        assert!(store.list_local_skills().unwrap().is_empty());
        assert!(!path(state, "codex").exists());
        assert_eq!(fs::read_to_string(&claude).unwrap(), "personal");
        let first = sync_skill_to_isolated_homes(&store, state, save("one", &[Vendor::Codex]))
            .unwrap()
            .0;
        let other = SkillChange::Save(NewLocalSkill {
            name: "trial-skill".into(),
            description: "Fixture".into(),
            body_md: "two".into(),
            synced_vendors: vec![Vendor::Agy],
        });
        assert!(sync_skill_to_isolated_homes(&store, state, other).is_err());
        assert!(!path(state, "agy").exists());
        assert_eq!(store.list_local_skills().unwrap(), [first]);
    }

    struct FaultGuard;

    impl FaultGuard {
        fn arm(vendor: &'static str, prefix_len: usize, crash: bool) -> Self {
            STAGING_WRITE_FAULT.with(|slot| {
                *slot.borrow_mut() = Some(StagingWriteFault {
                    vendor,
                    prefix_len,
                    crash,
                    fired: false,
                });
            });
            Self
        }
    }

    impl Drop for FaultGuard {
        fn drop(&mut self) {
            STAGING_WRITE_FAULT.with(|slot| {
                *slot.borrow_mut() = None;
            });
        }
    }

    fn pending_row<'a>(rows: &'a [Value], id: &str) -> &'a Value {
        rows.iter()
            .find(|r| r["id"].as_str() == Some(id))
            .expect("pending skill row present")
    }

    #[test]
    fn interrupted_staging_prefix_write_crashes_then_restarts_and_publishes_new_version() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path();
        let store = Store::open(state.join("db")).unwrap();
        let first = sync_skill_to_isolated_homes(
            &store,
            state,
            save("before", &[Vendor::Codex, Vendor::Claude]),
        )
        .unwrap()
        .0;
        let codex = path(state, "codex");
        let claude = path(state, "claude");
        let codex_v1 = fs::read(&codex).unwrap();
        let claude_v1 = fs::read(&claude).unwrap();
        let codex_note = codex.with_file_name("notes.md");
        let claude_note = claude.with_file_name("notes.md");
        let codex_user_tmp = codex.with_file_name(".polyclave-personal.tmp");
        fs::write(&codex_note, "keep-codex").unwrap();
        fs::write(&claude_note, "keep-claude").unwrap();
        fs::write(&codex_user_tmp, "keep-tmp").unwrap();

        let err = {
            let _fault = FaultGuard::arm("claude", 32, true);
            sync_skill_to_isolated_homes(
                &store,
                state,
                save("after", &[Vendor::Codex, Vendor::Claude]),
            )
            .unwrap_err()
        };
        assert!(matches!(err, Error::Refused(_)), "{err:?}");

        assert_eq!(active(&store), first);
        let pending = store.pending_local_skills().unwrap();
        assert_eq!(pending.len(), 1);
        let v2_dto = store
            .list_local_skills()
            .unwrap()
            .into_iter()
            .find(|s| s.id == pending[0])
            .unwrap();
        assert_eq!(v2_dto.supersedes_id.as_deref(), Some(first.id.as_str()));
        let v2_text = render(&v2_dto, "trial-skill");
        let claude_tmp = staging_path(&claude, &v2_text);
        let partial = fs::read(&claude_tmp).unwrap();
        assert_eq!(partial.len(), 32);
        assert!(partial.len() < v2_text.len());
        assert!(v2_text.as_bytes().starts_with(&partial));
        assert_eq!(fs::read(&claude).unwrap(), claude_v1);
        assert_eq!(fs::read_to_string(&codex_note).unwrap(), "keep-codex");
        assert_eq!(fs::read_to_string(&claude_note).unwrap(), "keep-claude");
        assert_eq!(fs::read_to_string(&codex_user_tmp).unwrap(), "keep-tmp");

        // Status read is read-only and does not treat the recoverable prefix as a conflict.
        let statuses = local_skill_statuses(&store, state).unwrap();
        let row = pending_row(&statuses, &v2_dto.id);
        assert_eq!(row["sync_pending"], true);
        assert!(row.get("sync_conflicts").is_none());
        assert_eq!(fs::read(&claude_tmp).unwrap(), partial);

        // Restart and resume: removes the interrupted prefix, re-stages, activates v2.
        drop(store);
        let store = Store::open(state.join("db")).unwrap();
        resume_pending_skills(&store, state).unwrap();
        assert_eq!(active(&store).id, v2_dto.id);
        assert_eq!(
            active(&store).supersedes_id.as_deref(),
            Some(first.id.as_str())
        );
        assert!(store.pending_local_skills().unwrap().is_empty());
        assert_eq!(fs::read_to_string(&codex).unwrap(), v2_text);
        assert_eq!(fs::read_to_string(&claude).unwrap(), v2_text);
        assert!(!claude_tmp.exists());
        assert!(!staging_path(&codex, &v2_text).exists());
        assert_eq!(fs::read_to_string(&codex_note).unwrap(), "keep-codex");
        assert_eq!(fs::read_to_string(&claude_note).unwrap(), "keep-claude");
        assert_eq!(fs::read_to_string(&codex_user_tmp).unwrap(), "keep-tmp");
        assert_ne!(fs::read(&codex).unwrap(), codex_v1);
    }

    #[test]
    fn interrupted_staging_prefix_with_compensation_restores_old_then_resumes() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path();
        let store = Store::open(state.join("db")).unwrap();
        let first = sync_skill_to_isolated_homes(
            &store,
            state,
            save("before", &[Vendor::Codex, Vendor::Claude]),
        )
        .unwrap()
        .0;
        let codex = path(state, "codex");
        let claude = path(state, "claude");
        let v1_bytes = fs::read(&codex).unwrap();

        {
            let _fault = FaultGuard::arm("claude", 17, false);
            assert!(sync_skill_to_isolated_homes(
                &store,
                state,
                save("after", &[Vendor::Codex, Vendor::Claude]),
            )
            .is_err());
        }
        assert_eq!(active(&store), first);
        assert_eq!(fs::read(&codex).unwrap(), v1_bytes);
        assert_eq!(fs::read(&claude).unwrap(), v1_bytes);
        let pending = store.pending_local_skills().unwrap();
        assert_eq!(pending.len(), 1);
        let v2_dto = store
            .list_local_skills()
            .unwrap()
            .into_iter()
            .find(|s| s.id == pending[0])
            .unwrap();
        let v2_text = render(&v2_dto, "trial-skill");
        let claude_tmp = staging_path(&claude, &v2_text);
        assert_eq!(fs::read(&claude_tmp).unwrap().len(), 17);

        let retried = sync_skill_to_isolated_homes(
            &store,
            state,
            save("after", &[Vendor::Codex, Vendor::Claude]),
        )
        .unwrap()
        .0;
        assert_eq!(retried.id, v2_dto.id);
        assert_eq!(active(&store).id, v2_dto.id);
        assert!(!claude_tmp.exists());
        assert_eq!(fs::read_to_string(&codex).unwrap(), v2_text);
        assert_eq!(fs::read_to_string(&claude).unwrap(), v2_text);
    }

    #[test]
    fn strict_prefix_staging_file_is_rebuilt_on_next_publication_and_empty_prefix_too() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path();
        let store = Store::open(state.join("db")).unwrap();
        let v1 = sync_skill_to_isolated_homes(&store, state, save("one", &[Vendor::Codex]))
            .unwrap()
            .0;
        let codex = path(state, "codex");
        let user_tmp = codex.with_file_name(".polyclave-personal.tmp");
        fs::write(&user_tmp, "untouched").unwrap();

        let v1_text = render(&v1, "trial-skill");
        let v1_tmp = staging_path(&codex, &v1_text);
        fs::write(&v1_tmp, &v1_text.as_bytes()[..12]).unwrap();
        let v2 = sync_skill_to_isolated_homes(&store, state, save("two", &[Vendor::Codex]))
            .unwrap()
            .0;
        assert!(!v1_tmp.exists());
        assert_eq!(active(&store).id, v2.id);
        assert_eq!(fs::read_to_string(&user_tmp).unwrap(), "untouched");

        let v2_text = render(&v2, "trial-skill");
        let v2_tmp = staging_path(&codex, &v2_text);
        fs::write(&v2_tmp, b"").unwrap();
        let v3 = sync_skill_to_isolated_homes(&store, state, save("three", &[Vendor::Codex]))
            .unwrap()
            .0;
        assert!(!v2_tmp.exists());
        assert_eq!(active(&store).id, v3.id);
        assert_eq!(fs::read_to_string(&user_tmp).unwrap(), "untouched");
    }

    #[test]
    fn foreign_staging_leftovers_stay_untouched_are_reported_and_keep_old_version_active() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path();
        let store = Store::open(state.join("db")).unwrap();
        let v1 = sync_skill_to_isolated_homes(&store, state, save("one", &[Vendor::Codex]))
            .unwrap()
            .0;
        let codex = path(state, "codex");
        let v1_bytes = fs::read(&codex).unwrap();
        let v1_text = render(&v1, "trial-skill");
        let note = codex.with_file_name("notes.md");
        fs::write(&note, "user-note").unwrap();

        // 1. Fresh publication (!retry): different bytes, longer file, directory,
        // complete exact match, and (on Unix) symlink and hard-linked prefix.
        let v1_tmp = staging_path(&codex, &v1_text);
        let v1_tmp_name = file_label(&v1_tmp);
        let assert_refused_and_reported = |expected_name: &str| {
            let err = sync_skill_to_isolated_homes(&store, state, save("two", &[Vendor::Codex]))
                .unwrap_err();
            assert!(
                err.to_string().contains(expected_name),
                "expected error to name {expected_name}, got: {err}"
            );
            assert_eq!(active(&store), v1);
            assert_eq!(store.list_local_skills().unwrap().len(), 1);
            assert_eq!(fs::read(&codex).unwrap(), v1_bytes);
            assert_eq!(fs::read_to_string(&note).unwrap(), "user-note");
            let statuses = local_skill_statuses(&store, state).unwrap();
            let conflicts = pending_row(&statuses, &v1.id)["sync_conflicts"]
                .as_array()
                .expect("sync_conflicts reported");
            assert!(
                conflicts
                    .iter()
                    .any(|c| c.as_str().is_some_and(|s| s.contains(expected_name))),
                "expected status conflicts to name {expected_name}, got: {conflicts:?}"
            );
        };

        // Different bytes (shorter, not a prefix).
        fs::write(&v1_tmp, b"foreign-bytes").unwrap();
        assert_refused_and_reported(&v1_tmp_name);
        assert_eq!(fs::read(&v1_tmp).unwrap(), b"foreign-bytes");
        fs::remove_file(&v1_tmp).unwrap();

        // Longer file (prefix + trailing byte).
        let mut longer = v1_text.clone().into_bytes();
        longer.push(b'!');
        fs::write(&v1_tmp, &longer).unwrap();
        assert_refused_and_reported(&v1_tmp_name);
        assert_eq!(fs::read(&v1_tmp).unwrap(), longer);
        fs::remove_file(&v1_tmp).unwrap();

        // Directory at staging name.
        fs::create_dir(&v1_tmp).unwrap();
        assert_refused_and_reported(&v1_tmp_name);
        assert!(fs::symlink_metadata(&v1_tmp).unwrap().is_dir());
        fs::remove_dir(&v1_tmp).unwrap();

        // Complete exact match on non-retry publication.
        fs::write(&v1_tmp, v1_text.as_bytes()).unwrap();
        assert_refused_and_reported(&v1_tmp_name);
        assert_eq!(fs::read_to_string(&v1_tmp).unwrap(), v1_text);
        fs::remove_file(&v1_tmp).unwrap();

        #[cfg(unix)]
        {
            // Symlink at staging name.
            let target = codex.with_file_name("outside-target.txt");
            fs::write(&target, &v1_text.as_bytes()[..8]).unwrap();
            std::os::unix::fs::symlink(&target, &v1_tmp).unwrap();
            assert_refused_and_reported(&v1_tmp_name);
            assert!(fs::symlink_metadata(&v1_tmp)
                .unwrap()
                .file_type()
                .is_symlink());
            assert_eq!(fs::read(&target).unwrap(), &v1_text.as_bytes()[..8]);
            fs::remove_file(&v1_tmp).unwrap();

            // Hard link to a user file containing a strict prefix.
            fs::hard_link(&target, &v1_tmp).unwrap();
            assert_refused_and_reported(&v1_tmp_name);
            assert!(fs::symlink_metadata(&v1_tmp).unwrap().is_file());
            assert_eq!(fs::read(&target).unwrap(), &v1_text.as_bytes()[..8]);
            fs::remove_file(&v1_tmp).unwrap();
            fs::remove_file(&target).unwrap();
        }

        // 2. Pending recovery (retry == true): foreign file stays, reported, old stays active.
        let plan = store
            .prepare_local_skill(save("two", &[Vendor::Codex]), |_| Ok(()))
            .unwrap();
        let v2_text = render(&plan.target, "trial-skill");
        let v2_tmp = staging_path(&codex, &v2_text);
        let v2_tmp_name = file_label(&v2_tmp);
        fs::write(&v2_tmp, b"unknown-leftover").unwrap();

        let err =
            sync_skill_to_isolated_homes(&store, state, save("two", &[Vendor::Codex])).unwrap_err();
        assert!(err.to_string().contains(&v2_tmp_name), "{err}");
        assert_eq!(fs::read(&v2_tmp).unwrap(), b"unknown-leftover");
        assert_eq!(active(&store), v1);
        assert_eq!(
            store.pending_local_skills().unwrap(),
            std::slice::from_ref(&plan.target.id)
        );
        assert_eq!(fs::read(&codex).unwrap(), v1_bytes);
        assert_eq!(fs::read_to_string(&note).unwrap(), "user-note");

        let statuses = local_skill_statuses(&store, state).unwrap();
        let conflicts = pending_row(&statuses, &plan.target.id)["sync_conflicts"]
            .as_array()
            .expect("sync_conflicts reported");
        assert!(
            conflicts
                .iter()
                .any(|c| c.as_str().is_some_and(|s| s.contains(&v2_tmp_name))),
            "expected status conflicts to name {v2_tmp_name}, got: {conflicts:?}"
        );
        // GET stays read-only and never removes the foreign file.
        assert_eq!(fs::read(&v2_tmp).unwrap(), b"unknown-leftover");
    }

    #[test]
    fn staging_conflict_during_publish_compensates_previous_vendor_all_or_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path();
        let store = Store::open(state.join("db")).unwrap();
        let v1 = sync_skill_to_isolated_homes(
            &store,
            state,
            save("one", &[Vendor::Codex, Vendor::Claude]),
        )
        .unwrap()
        .0;
        let codex = path(state, "codex");
        let claude = path(state, "claude");
        let v1_bytes = fs::read(&codex).unwrap();
        let codex_note = codex.with_file_name("notes.md");
        let claude_note = claude.with_file_name("notes.md");
        fs::write(&codex_note, "keep-c").unwrap();
        fs::write(&claude_note, "keep-l").unwrap();

        let plan = store
            .prepare_local_skill(save("two", &[Vendor::Codex, Vendor::Claude]), |_| Ok(()))
            .unwrap();
        let v2_text = render(&plan.target, "trial-skill");
        let claude_tmp = staging_path(&claude, &v2_text);
        let claude_tmp_name = file_label(&claude_tmp);
        fs::write(&claude_tmp, b"foreign-claude").unwrap();

        let err = publish_plan(&store, state, &plan).unwrap_err();
        assert!(err.to_string().contains(&claude_tmp_name), "{err}");
        assert_eq!(active(&store), v1);
        assert_eq!(
            store.pending_local_skills().unwrap(),
            std::slice::from_ref(&plan.target.id)
        );
        assert_eq!(fs::read(&codex).unwrap(), v1_bytes);
        assert_eq!(fs::read(&claude).unwrap(), v1_bytes);
        assert_eq!(fs::read(&claude_tmp).unwrap(), b"foreign-claude");
        assert_eq!(fs::read_to_string(&codex_note).unwrap(), "keep-c");
        assert_eq!(fs::read_to_string(&claude_note).unwrap(), "keep-l");

        let statuses = local_skill_statuses(&store, state).unwrap();
        let row = pending_row(&statuses, &plan.target.id);
        assert_eq!(row["effective_versions"], json!({"codex": 1, "claude": 1}));
        let conflicts = row["sync_conflicts"].as_array().unwrap();
        assert!(conflicts
            .iter()
            .any(|c| c.as_str().is_some_and(|s| s.contains(&claude_tmp_name))));
    }
}
