//! Host-side copying across a writable home boundary. Keep directory handles
//! alive through publication; canonicalizing a path before copying is not enough.
use std::ffi::OsStr;
use std::fs::File;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};

#[cfg(unix)]
mod unix;
#[cfg(windows)]
use crate::platform::private_files as imp;
#[cfg(unix)]
use unix as imp;

pub(crate) fn unsafe_entry() -> io::Error {
    io::Error::new(
        ErrorKind::PermissionDenied,
        "private entry changed or is unsafe; check owner and permissions",
    )
}

fn leaf(name: &OsStr) -> io::Result<()> {
    if Path::new(name).file_name() != Some(name) || name.as_encoded_bytes().contains(&0) {
        return Err(unsafe_entry());
    }
    #[cfg(windows)]
    if name.as_encoded_bytes().contains(&b':') {
        return Err(unsafe_entry());
    }
    Ok(())
}

/// A checked directory, including the identity of the open object.
pub struct Dir {
    path: PathBuf,
    handle: imp::Handle,
    id: String,
    private: bool,
}

impl Dir {
    /// Vendor sources may be readable, but not writable by another account.
    pub fn source(path: &Path) -> io::Result<Self> {
        Self::open(path, false)
    }

    pub fn private(path: &Path) -> io::Result<Self> {
        Self::open(path, true)
    }

    fn open(path: &Path, private: bool) -> io::Result<Self> {
        let handle = imp::open(path)?;
        let id = imp::check(handle.file(), true, private)?;
        Ok(Self {
            path: path.to_owned(),
            handle,
            id,
            private,
        })
    }

    /// Close an owned folder that only lacks `0700` (an older release left it
    /// at the default umask). A folder others can write to stays refused.
    #[cfg(unix)]
    pub fn tighten(path: &Path) -> io::Result<Self> {
        use std::os::unix::fs::PermissionsExt;
        let open = Self::source(path)?;
        open.handle
            .file()
            .set_permissions(std::fs::Permissions::from_mode(0o700))?;
        let closed = Self::private(path)?;
        if closed.id != open.id {
            return Err(unsafe_entry());
        }
        Ok(closed)
    }

    pub fn ensure(path: &Path) -> io::Result<Self> {
        let parent = Self::source(path.parent().ok_or_else(unsafe_entry)?)?;
        let name = path.file_name().ok_or_else(unsafe_entry)?;
        leaf(name)?;
        match parent.handle.mkdir(name) {
            Ok(()) => (),
            Err(e) if e.kind() == ErrorKind::AlreadyExists => (),
            Err(e) => return Err(e),
        }
        let child = Self::private(path)?;
        parent.verify()?;
        Ok(child)
    }

    pub fn identity(&self) -> &str {
        &self.id
    }

    pub fn verify(&self) -> io::Result<()> {
        if Self::open(&self.path, self.private)?.id != self.id {
            return Err(unsafe_entry());
        }
        Ok(())
    }

    /// Only regular, single-link files. No following links or opening a FIFO
    /// for a blocking read. File identity comes from the same handle as the data.
    pub fn read(&self, name: &OsStr, private: bool) -> io::Result<File> {
        leaf(name)?;
        let file = self.handle.read(name)?;
        imp::check(&file, false, private)?;
        self.verify()?;
        Ok(file)
    }

    /// Move between two checked directories for publication or quarantine.
    /// A conflicting name is never removed, even on the recovery path.
    pub fn move_new(&self, name: &OsStr, into: &Self, dest: &OsStr) -> io::Result<()> {
        leaf(name)?;
        leaf(dest)?;
        if !self.private || !into.private {
            return Err(unsafe_entry());
        }
        self.verify()?;
        into.verify()?;
        self.handle.publish(name, &into.handle, dest)?;
        self.verify()?;
        into.verify()
    }

    /// Create privately and publish only a complete file. Never replace the
    /// destination, including if another writer got there during the copy.
    pub fn write_new(
        &self,
        name: &OsStr,
        temp: &OsStr,
        write: impl FnOnce(&mut File) -> io::Result<()>,
    ) -> io::Result<()> {
        leaf(name)?;
        leaf(temp)?;
        if !self.private || name == temp {
            return Err(unsafe_entry());
        }
        self.verify()?;
        let mut file = self.handle.create(temp)?;
        let id = imp::check(&file, false, true)?;
        let result = write(&mut file).and_then(|_| file.sync_all());
        drop(file);
        let check_temp = || -> io::Result<()> {
            if imp::check(&self.read(temp, true)?, false, true)? != id {
                return Err(unsafe_entry());
            }
            Ok(())
        };
        if let Err(e) = result
            .and_then(|_| check_temp())
            .and_then(|_| self.handle.publish(temp, &self.handle, name))
        {
            // Never remove a replacement, even while unwinding a failed write.
            if check_temp().is_ok() {
                let _ = self.handle.unlink(temp);
            }
            return Err(e);
        }
        if imp::check(&self.read(name, true)?, false, true)? != id {
            return Err(unsafe_entry());
        }
        Ok(())
    }
}

pub fn file_identity(file: &File) -> io::Result<String> {
    imp::check(file, false, false)
}

/// The part of a file identity that survives a host-owned move between
/// directories. Windows omits creation time: NTFS file system tunneling can
/// stamp a recently vacated destination's creation time onto the moved file.
pub fn file_key(file: &File) -> io::Result<String> {
    imp::key(file)
}

/// The number of hard links to an open file. Windows only: Unix callers read
/// `nlink` from the metadata, while the std accessor on Windows is unstable.
#[cfg(windows)]
pub fn link_count(file: &File) -> io::Result<u32> {
    imp::link_count(file)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn a_failed_copy_does_not_publish_or_overwrite_a_neighbor() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("copies");
        let dir = Dir::ensure(&path).unwrap();
        let publish = |winner: bool| {
            dir.write_new(OsStr::new("history"), OsStr::new("scratch"), |f| {
                f.write_all(b"partial")?;
                if winner {
                    crate::write_private_file(&path.join("history"), b"original")
                } else {
                    Err(io::Error::other("interrupted"))
                }
            })
        };
        assert!(publish(false).is_err());
        assert!(!path.join("history").exists());
        assert!(publish(true).is_err());
        assert_eq!(std::fs::read(path.join("history")).unwrap(), b"original");
        assert!(!path.join("scratch").exists());
    }

    #[cfg(unix)]
    #[test]
    fn directory_swapped_after_open_cannot_receive_the_copy() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("copies");
        let saved = root.path().join("saved");
        let dir = Dir::ensure(&path).unwrap();
        assert!(dir
            .write_new(OsStr::new("history"), OsStr::new("scratch"), |f| {
                f.write_all(b"history")?;
                std::fs::rename(&path, &saved)?;
                crate::create_private_dir(&path)
            })
            .is_err());
        assert!(!path.join("history").exists());
        assert!(!saved.join("history").exists());
        assert!(!path.join("scratch").exists());
    }
}
