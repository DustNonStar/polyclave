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

fn conflict() -> Error {
    Error::Refused("Skill destination is not an unchanged host-managed file".into())
}

fn unavailable(_: std::io::Error) -> Error {
    Error::Refused("Skill destination unavailable".into())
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
    // Recovery may find both names for the same fully staged file if the
    // process died between link and unlink. Never sweep by filename prefix.
    fn check_staging(&self, retry: bool) -> Result<()> {
        let Some(path) = self.destination(false)? else {
            return Ok(());
        };
        for text in [self.before, self.after].into_iter().flatten() {
            let tmp = staging_path(&path, text);
            let meta = match fs::symlink_metadata(&tmp) {
                Ok(m) => m,
                Err(e) if e.kind() == ErrorKind::NotFound => continue,
                Err(e) => return Err(unavailable(e)),
            };
            if !retry
                || linked(&meta)
                || !meta.is_file()
                || meta.len() != text.len() as u64
                || fs::read(&tmp).map_err(unavailable)? != text.as_bytes()
            {
                return Err(conflict());
            }
            fs::remove_file(tmp).map_err(unavailable)?;
        }
        Ok(())
    }

    fn destination(&self, create: bool) -> Result<Option<PathBuf>> {
        let root = canonical_real_path(self.state).map_err(unavailable)?;
        let mut parent = root.clone();
        for segment in ["isolated-homes", self.vendor, "skills", self.dir] {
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
                Ok(_) => return Err(conflict()),
                Err(e) if !create && e.kind() == ErrorKind::NotFound => return Ok(None),
                Err(e) => return Err(unavailable(e)),
            }
        }
        let real = canonical_real_path(&parent).map_err(unavailable)?;
        if !real.starts_with(root.join("isolated-homes")) {
            return Err(conflict());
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
            return Err(conflict());
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            if meta.nlink() != 1 {
                return Err(conflict());
            }
        }
        let mut expected = [self.before, self.after.filter(|_| allow_target)]
            .into_iter()
            .flatten()
            .filter(|v| v.len() as u64 == meta.len())
            .peekable();
        expected.peek().ok_or_else(conflict)?;
        let mut got = Vec::new();
        fs::File::open(path)
            .map_err(unavailable)?
            .take(meta.len() + 1)
            .read_to_end(&mut got)
            .map_err(unavailable)?;
        expected
            .find(|s| s.as_bytes() == got)
            .map(Some)
            .ok_or_else(conflict)
    }

    fn publish(&self, restoring: bool, retry: bool) -> Result<()> {
        let desired = if restoring { self.before } else { self.after };
        let observed = self.inspect(restoring || retry)?;
        if observed == desired {
            return Ok(());
        }
        let path = self.destination(desired.is_some())?.ok_or_else(conflict)?;
        if let Some(text) = desired {
            let tmp = staging_path(&path, text);
            write_private_file(&tmp, text.as_bytes()).map_err(unavailable)?;
            let result = (|| {
                if self.inspect(restoring || retry)? != observed {
                    return Err(conflict());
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
                return Err(conflict());
            }
            fs::remove_file(&path).map_err(unavailable)?;
        }
        #[cfg(unix)]
        fs::File::open(path.parent().ok_or_else(conflict)?)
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
                    return Err(conflict());
                }
            }
            store.finish_local_skill(plan)
        })();
        match result {
            Ok(dto) => Ok((dto, files.iter().filter(|p| p.after.is_some()).count())),
            Err(_) => {
                // A new user edit blocks compensation too. Keep the journal;
                // never make a conflict disappear by overwriting the user's file.
                for file in files.iter().rev() {
                    let _ = file.publish(true, true);
                }
                Err(Error::Refused(
                    "Skill synchronization pending; retry this version".into(),
                ))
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
        if waiting {
            let plan = store.pending_skill_plan(skill.id)?;
            row["effective_versions"] = projections(state, &plan, |files| {
                let mut versions = json!({});
                for file in files {
                    let version = match file.inspect(true) {
                        Ok(Some(text)) if Some(text) == file.after => Some(plan.target.version),
                        Ok(Some(_)) => plan.current.as_ref().map(|s| s.version),
                        _ => None,
                    };
                    versions[file.vendor] = json!(version);
                }
                Ok(versions)
            })?;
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
}
