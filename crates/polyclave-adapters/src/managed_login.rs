//! Provenance belongs to the host, not to the writable vendor home. Missing
//! evidence stops automatic use; a regular file is never assumed to be ours.
use super::{private_copy, Error};
use polyclave_os::private_fs::{file_identity, Dir};
use serde::{Deserialize, Serialize};
use std::ffi::OsStr;
use std::fs::{self, File};
use std::io::{ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use uuid::Uuid;

#[derive(Serialize, Deserialize, PartialEq)]
struct Record {
    configured: PathBuf,
    source: PathBuf,
    source_root: String,
    source_parent: String,
    destination_parent: String,
    version: Version,
}

#[derive(Serialize, Deserialize, PartialEq)]
struct Version {
    identity: String,
    digest: Option<String>,
}

fn temporary() -> String {
    format!("{}.tmp", Uuid::new_v4())
}

fn exists(path: &Path) -> Result<bool, Error> {
    match path.symlink_metadata() {
        Ok(_) => Ok(true),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e.into()),
    }
}

fn lock(registry: &Dir, key: &str) -> Result<File, Error> {
    let name = format!("{key}.lock");
    let file = match registry.read(name.as_ref(), true) {
        Ok(file) => file,
        Err(e) if e.kind() == ErrorKind::NotFound => {
            match registry.write_new(name.as_ref(), temporary().as_ref(), |_| Ok(())) {
                Ok(()) => (),
                Err(e) if e.kind() == ErrorKind::AlreadyExists => (),
                Err(e) => return Err(e.into()),
            }
            registry.read(name.as_ref(), true)?
        }
        Err(e) => return Err(e.into()),
    };
    file.lock()?;
    Ok(file)
}

fn read_record(registry: &Dir, key: &OsStr) -> Result<Option<Record>, Error> {
    match registry.read(key, true) {
        Ok(file) => serde_json::from_reader(file.take(64 * 1024))
            .map(Some)
            .map_err(|_| Error::LoginNeedsRelink),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

fn version(path: &Path, source: &Path, copy: bool) -> Result<Version, Error> {
    if copy {
        let dir = Dir::private(path.parent().ok_or(Error::Invalid)?)?;
        let file = dir.read(path.file_name().ok_or(Error::Invalid)?, true)?;
        return Ok(Version {
            identity: file_identity(&file)?,
            digest: Some(polyclave_store::private_copy_digest(&file)?),
        });
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let m = path.symlink_metadata()?;
        if !m.is_symlink()
            || !polyclave_os::is_owned_by_current_user(&m)
            || m.nlink() != 1
            || fs::read_link(path)? != source
        {
            return Err(Error::LoginNeedsRelink);
        }
        Ok(Version {
            identity: format!("{}:{}:{:?}", m.dev(), m.ino(), m.created().ok()),
            digest: None,
        })
    }
    #[cfg(windows)]
    {
        let _ = source;
        Err(Error::LoginNeedsRelink)
    }
}

fn copy_key(path: &Path) -> Result<String, Error> {
    let dir = Dir::private(path.parent().ok_or(Error::Invalid)?)?;
    let file = dir.read(path.file_name().ok_or(Error::Invalid)?, true)?;
    Ok(polyclave_os::private_fs::file_key(&file)?)
}

fn is_refreshing(entry: &str) -> bool {
    matches!(
        entry,
        "antigravity-unified-session" | "antigravity-cli/antigravity-oauth-token-unified"
    )
}

#[cfg(unix)]
fn single_link(meta: &fs::Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;
    meta.nlink() == 1
}

fn is_reparse_or_symlink(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        // FILE_ATTRIBUTE_REPARSE_POINT
        if meta.file_attributes() & 0x400 != 0 {
            return true;
        }
    }
    meta.file_type().is_symlink()
}

/// A refreshed destination is discardable only when it is an ordinary,
/// single-link file owned by this user. `owned` is separate so the
/// ownership gate can be tested without chown privileges.
#[cfg(unix)]
fn discardable_identity(meta: &fs::Metadata, owned: bool) -> Option<String> {
    use std::os::unix::fs::MetadataExt;
    if !meta.is_file() || is_reparse_or_symlink(meta) || !owned || !single_link(meta) {
        return None;
    }
    Some(format!(
        "{}:{}:{:?}",
        meta.dev(),
        meta.ino(),
        meta.created().ok()
    ))
}

#[cfg(unix)]
fn discardable_at(path: &Path) -> Option<String> {
    let meta = fs::symlink_metadata(path).ok()?;
    discardable_identity(&meta, polyclave_os::is_owned_by_current_user(&meta))
}

/// Windows: the link count and file index need an open handle (the std
/// accessors are unstable). The file is opened for its handle only and never
/// read; a reparse point is refused before opening, and the caller checks the
/// moved object again.
#[cfg(windows)]
fn discardable_at(path: &Path) -> Option<String> {
    let meta = fs::symlink_metadata(path).ok()?;
    if !meta.is_file() || is_reparse_or_symlink(&meta) {
        return None;
    }
    let file = File::open(path).ok()?;
    let opened = file.metadata().ok()?;
    if !opened.is_file()
        || is_reparse_or_symlink(&opened)
        || polyclave_os::private_fs::link_count(&file).ok()? != 1
    {
        return None;
    }
    polyclave_os::private_fs::file_key(&file).ok()
}

struct Ledger {
    dir: Dir,
    path: PathBuf,
    copy: bool,
}

impl Ledger {
    /// Withdraw from use without unlinking a path a worker could swap. Check
    /// the actual moved object again before any deletion. A failed restore
    /// leaves the original in the host-only directory, never overwrites a file.
    fn withdraw(&self, parent: &Dir, dst: &Path, old: &Record) -> Result<String, Error> {
        let name = dst.file_name().ok_or(Error::Invalid)?;
        if parent.identity() != old.destination_parent
            || version(dst, &old.source, self.copy).ok().as_ref() != Some(&old.version)
        {
            return Err(Error::LoginNeedsRelink);
        }
        let held = temporary();
        parent.move_new(name, &self.dir, held.as_ref())?;
        let moved = self.path.join(&held);
        if version(&moved, &old.source, self.copy).ok().as_ref() != Some(&old.version) {
            let _ = self.dir.move_new(held.as_ref(), parent, name);
            return Err(Error::LoginNeedsRelink);
        }
        Ok(held)
    }

    // Local disassociation only. Removing a copy does not revoke any
    // vendor-side grant. A vanished source root is not a logout signal.
    fn revoke_local(&self, parent: &Dir, dst: &Path, key: &str, old: &Record) -> Result<(), Error> {
        let held = self.withdraw(parent, dst, old)?;
        fs::remove_file(self.path.join(key))?;
        fs::remove_file(self.path.join(held))?;
        Ok(())
    }

    /// A vendor refresh replaces the managed entry with a new regular file.
    /// Quarantine it in the host-only registry without opening it, verify the
    /// moved object is still the same regular single-link file owned by this
    /// user, then delete it. A failed check restores it and refuses.
    fn discard_refreshed(&self, parent: &Dir, dst: &Path, before: &str) -> Result<(), Error> {
        let name = dst.file_name().ok_or(Error::Invalid)?;
        if discardable_at(dst).as_deref() != Some(before) {
            return Err(Error::LoginNeedsRelink);
        }
        let held = temporary();
        parent
            .move_new(name, &self.dir, held.as_ref())
            .map_err(|_| Error::LoginNeedsRelink)?;
        let moved = self.path.join(&held);
        if discardable_at(&moved).as_deref() != Some(before) {
            let _ = self.dir.move_new(held.as_ref(), parent, name);
            return Err(Error::LoginNeedsRelink);
        }
        fs::remove_file(moved)?;
        Ok(())
    }

    /// The previous release linked a vendor home's login straight to the
    /// user's file, with no record here. Take back only such a link: a
    /// symlink we own, with one name, pointing at this source's login. It is
    /// moved into the host-only registry and checked again before removal,
    /// so a path swapped meanwhile is restored, never deleted. The caller
    /// then links the login afresh and records it.
    #[cfg(unix)]
    fn adopt_legacy_link(
        &self,
        dst: &Path,
        source: Option<&Path>,
        entry: &str,
    ) -> Result<(), Error> {
        use std::os::unix::fs::MetadataExt;
        let source = source.ok_or(Error::LoginNeedsRelink)?;
        // Both releases link to `<canonical source>/<entry>` when the login
        // file is a regular file, the only kind this release accepts.
        let expected = polyclave_os::canonical_real_path(source)?.join(entry);
        let ours = |path: &Path| -> Option<(u64, u64)> {
            let m = path.symlink_metadata().ok()?;
            if !m.is_symlink() || !polyclave_os::is_owned_by_current_user(&m) || m.nlink() != 1 {
                return None;
            }
            let target = fs::read_link(path).ok()?;
            (target == expected).then(|| (m.dev(), m.ino()))
        };
        let before = ours(dst).ok_or(Error::LoginNeedsRelink)?;
        let name = dst.file_name().ok_or(Error::Invalid)?;
        let parent_path = dst.parent().ok_or(Error::Invalid)?;
        // A nested login folder (agy) may still carry the old umask mode.
        let parent = if Path::new(entry).components().count() > 1 {
            Dir::tighten(parent_path)?
        } else {
            Dir::private(parent_path)?
        };
        let held = temporary();
        parent.move_new(name, &self.dir, held.as_ref())?;
        let moved = self.path.join(&held);
        if ours(&moved) != Some(before) {
            let _ = self.dir.move_new(held.as_ref(), &parent, name);
            return Err(Error::LoginNeedsRelink);
        }
        fs::remove_file(moved)?;
        Ok(())
    }

    #[cfg(windows)]
    fn adopt_legacy_link(&self, _: &Path, _: Option<&Path>, _: &str) -> Result<(), Error> {
        Err(Error::LoginNeedsRelink)
    }

    fn sync_entry(
        &self,
        key: &str,
        home: &Path,
        source: Option<&Path>,
        entry: &str,
    ) -> Result<(), Error> {
        let old = read_record(&self.dir, key.as_ref())?;
        let dst = home.join(entry);
        let name = dst.file_name().ok_or(Error::Invalid)?;
        let parent_path = dst.parent().ok_or(Error::Invalid)?;
        if old.is_none() && !self.copy && exists(&dst)? {
            self.adopt_legacy_link(&dst, source, entry)?;
        }
        // Do not even open an unowned credential for reading.
        if exists(&dst)? != old.is_some() {
            return Err(Error::LoginNeedsRelink);
        }
        let mut refreshed = None;
        let prior_parent = if let Some(record) = &old {
            let parent = Dir::private(parent_path).map_err(|_| Error::LoginNeedsRelink)?;
            if record.destination_parent != parent.identity() {
                return Err(Error::LoginNeedsRelink);
            }
            if version(&dst, &record.source, self.copy).ok().as_ref() != Some(&record.version) {
                if !is_refreshing(entry) {
                    return Err(Error::LoginNeedsRelink);
                }
                let Some(identity) = discardable_at(&dst) else {
                    return Err(Error::LoginNeedsRelink);
                };
                refreshed = Some(identity);
            }
            Some(parent)
        } else {
            None
        };
        let Some(source) = source else {
            return if old.is_none() {
                Ok(())
            } else {
                Err(Error::LoginUnavailable)
            };
        };
        let src = source.join(entry);
        // A vanished source directory (including an agy login's nested
        // parent) is not a positive observation that its file was removed.
        let source_dirs = Dir::source(source).and_then(|root| {
            let parent = Dir::source(src.parent().expect("credential has a parent"))?;
            Ok((root, parent))
        });
        let (root, src_parent) = match source_dirs {
            Ok(dirs) => dirs,
            Err(e) if e.kind() == ErrorKind::NotFound => {
                if let (Some(record), Some(parent)) = (&old, &prior_parent) {
                    if record.configured == source {
                        return Err(Error::LoginUnavailable);
                    }
                    // The configured location changed: detach only the
                    // matching local copy, never the previous source.
                    return self.revoke_local(parent, &dst, key, record);
                }
                return Ok(());
            }
            Err(_) => return Err(Error::LoginUnavailable),
        };
        if old.as_ref().is_some_and(|r| {
            r.configured == source
                && (r.source_root != root.identity() || r.source_parent != src_parent.identity())
        }) {
            return Err(Error::LoginNeedsRelink);
        }
        let file = match src_parent.read(name, false) {
            Ok(file) => file,
            Err(e) if e.kind() == ErrorKind::NotFound => {
                root.verify()?;
                src_parent.verify()?;
                if let (Some(record), Some(parent)) = (&old, &prior_parent) {
                    self.revoke_local(parent, &dst, key, record)?;
                }
                return Ok(());
            }
            Err(_) => return Err(Error::LoginUnavailable),
        };
        let canonical = polyclave_os::canonical_real_path(source)?.join(entry);
        if file_identity(&file)? != file_identity(&private_copy::open_source(&canonical)?)? {
            return Err(Error::LoginUnavailable);
        }
        let digest = self
            .copy
            .then(|| polyclave_store::private_copy_digest(&file))
            .transpose()?;
        let unchanged = old
            .as_ref()
            .is_some_and(|r| r.source == canonical && r.version.digest == digest);
        if refreshed.is_none() && unchanged {
            root.verify()?;
            return Ok(());
        }

        let parent = match prior_parent {
            Some(parent) => parent,
            None => Dir::ensure(parent_path)?,
        };
        let pending = temporary();
        let staged = self.path.join(&pending);
        if self.copy {
            private_copy::copy_open(&src_parent, name, &self.dir, pending.as_ref())?;
        } else {
            #[cfg(unix)]
            std::os::unix::fs::symlink(&canonical, &staged)?;
            #[cfg(windows)]
            return Err(Error::LoginNeedsRelink);
        }
        let staged_version = version(&staged, &canonical, self.copy)?;
        if staged_version.digest != digest
            || file_identity(&file)? != file_identity(&private_copy::open_source(&src)?)?
        {
            return Err(Error::LoginUnavailable);
        }
        let staged_key = self.copy.then(|| copy_key(&staged)).transpose()?;
        root.verify()?;
        let held = if let Some(identity) = refreshed.as_deref() {
            parent.verify().map_err(|_| Error::LoginNeedsRelink)?;
            self.discard_refreshed(&parent, &dst, identity)?;
            None
        } else if let Some(record) = &old {
            Some(self.withdraw(&parent, &dst, record)?)
        } else {
            None
        };
        if let Err(e) = self.dir.move_new(pending.as_ref(), &parent, name) {
            if let Some(held) = held {
                let _ = self.dir.move_new(held.as_ref(), &parent, name);
            }
            return Err(e.into());
        }
        // Record the published destination's identity, not the staged file's:
        // on Windows the destination name may have just been vacated and NTFS
        // tunneling can restore its previous creation time onto the new copy.
        let published = version(&dst, &canonical, self.copy)?;
        let published_matches = if self.copy {
            let published_key = copy_key(&dst)?;
            published.digest == digest && staged_key.as_deref() == Some(published_key.as_str())
        } else {
            published == staged_version
        };
        if !published_matches {
            return Err(Error::LoginNeedsRelink);
        }
        let record = Record {
            configured: source.to_owned(),
            source: canonical,
            source_root: root.identity().to_owned(),
            source_parent: src_parent.identity().to_owned(),
            destination_parent: parent.identity().to_owned(),
            version: published,
        };
        let bytes = serde_json::to_vec(&record).map_err(|_| Error::LoginNeedsRelink)?;
        let next = temporary();
        self.dir
            .write_new(next.as_ref(), temporary().as_ref(), |out| {
                out.write_all(&bytes)
            })?;
        self.dir.verify()?;
        fs::rename(self.path.join(next), self.path.join(key))?;
        if let Some(held) = held {
            fs::remove_file(self.path.join(held))?;
        }
        Ok(())
    }
}

pub(super) fn sync(
    state: &Path,
    home: &Path,
    key: &str,
    source: Option<&Path>,
    entries: &[&str],
) -> Result<(), Error> {
    if entries.is_empty() {
        return Ok(());
    }
    let path = state.join("private-copies");
    let ledger = Ledger {
        dir: Dir::private(&path)?,
        path,
        copy: cfg!(windows),
    };
    let _lock = lock(&ledger.dir, key)?;
    for entry in entries {
        let slot = format!("{key}-{}.json", entry.replace('/', "_"));
        ledger.sync_entry(&slot, home, source, entry)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    // Exercise the Windows copy policy on Unix too, without changing the
    // platform's production link policy or calling any vendor.
    #[test]
    fn copied_login_requires_identity_and_content_and_only_revokes_the_copy() {
        for edit in ["unchanged", "edited", "replaced"] {
            let state = tempfile::tempdir().unwrap();
            let source = state.path().join("user");
            let home = state.path().join("worker");
            let path = state.path().join("registry");
            let ledger = Ledger {
                dir: Dir::ensure(&path).unwrap(),
                path,
                copy: true,
            };
            let parent = Dir::ensure(&home).unwrap();
            fs::create_dir(&source).unwrap();
            let src = source.join("login");
            let dst = home.join("login");
            let prepare = || ledger.sync_entry("slot", &home, Some(&source), "login");
            fs::write(&src, b"fixture1").unwrap();
            prepare().unwrap();
            assert_eq!(fs::read(&dst).unwrap(), b"fixture1");
            fs::write(&src, b"fixture2").unwrap();
            prepare().unwrap();
            prepare().unwrap();
            assert_eq!(fs::read(&dst).unwrap(), b"fixture2");
            let record = read_record(&ledger.dir, "slot".as_ref()).unwrap().unwrap();
            let data = fs::read_to_string(ledger.path.join("slot")).unwrap();
            assert!(!data.contains("fixture1") && !data.contains("fixture2"));
            match edit {
                "edited" => fs::write(&dst, b"manually").unwrap(),
                "replaced" => {
                    fs::rename(&dst, home.join("saved")).unwrap();
                    polyclave_os::write_private_file(&dst, b"fixture2").unwrap();
                }
                _ => (),
            }
            let result = ledger.revoke_local(&parent, &dst, "slot", &record);
            if edit == "unchanged" {
                result.unwrap();
                assert!(!dst.exists());
            } else {
                assert!(result.is_err());
                assert_eq!(
                    fs::read(&dst).unwrap(),
                    if edit == "edited" {
                        b"manually"
                    } else {
                        b"fixture2"
                    }
                );
                fs::remove_file(&src).unwrap();
                assert!(prepare().is_err());
                assert!(dst.exists());
                continue;
            }
            assert_eq!(fs::read(src).unwrap(), b"fixture2");
        }
    }

    #[cfg(unix)]
    #[test]
    fn discardable_refresh_requires_regular_single_link_owned_file() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("token");
        fs::write(&file, b"fixture").unwrap();
        let meta = fs::symlink_metadata(&file).unwrap();
        assert!(discardable_identity(&meta, true).is_some());
        assert!(discardable_identity(&meta, false).is_none());

        let hard = dir.path().join("token-hard");
        fs::hard_link(&file, &hard).unwrap();
        let meta = fs::symlink_metadata(&file).unwrap();
        assert!(!single_link(&meta));
        assert!(discardable_identity(&meta, true).is_none());
        fs::remove_file(&hard).unwrap();

        let link = dir.path().join("token-link");
        std::os::unix::fs::symlink(&file, &link).unwrap();
        let meta = fs::symlink_metadata(&link).unwrap();
        assert!(discardable_identity(&meta, true).is_none());

        let folder = dir.path().join("folder");
        fs::create_dir(&folder).unwrap();
        let meta = fs::symlink_metadata(&folder).unwrap();
        assert!(discardable_identity(&meta, true).is_none());
    }
}
