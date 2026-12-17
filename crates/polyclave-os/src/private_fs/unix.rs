use super::{unsafe_entry, File, OsStr, Path};
use std::ffi::CString;
use std::io;
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::Component;

fn c(name: &OsStr) -> io::Result<CString> {
    CString::new(name.as_bytes()).map_err(|_| unsafe_entry())
}

fn ok(result: i32) -> io::Result<()> {
    if result < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

pub(super) struct Handle(File);

impl Handle {
    pub fn file(&self) -> &File {
        &self.0
    }
    fn at(&self, name: &OsStr, flags: i32) -> io::Result<File> {
        let name = c(name)?;
        // SAFETY: the live directory descriptor and CString cover this call.
        // The returned descriptor is new and is immediately owned by File.
        let fd = unsafe {
            libc::openat(
                self.0.as_raw_fd(),
                name.as_ptr(),
                flags | libc::O_NOFOLLOW | libc::O_CLOEXEC,
                0o600 as libc::c_uint,
            )
        };
        ok(fd)?;
        Ok(unsafe { File::from_raw_fd(fd) })
    }
    pub fn mkdir(&self, name: &OsStr) -> io::Result<()> {
        ok(unsafe { libc::mkdirat(self.0.as_raw_fd(), c(name)?.as_ptr(), 0o700) })
    }
    pub fn read(&self, name: &OsStr) -> io::Result<File> {
        self.at(name, libc::O_RDONLY | libc::O_NONBLOCK)
    }
    pub fn create(&self, name: &OsStr) -> io::Result<File> {
        self.at(name, libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL)
    }
    pub fn publish(&self, temp: &OsStr, into: &Self, name: &OsStr) -> io::Result<()> {
        let fd = self.0.as_raw_fd();
        let target = into.0.as_raw_fd();
        let (src, dst) = (c(temp)?, c(name)?);
        #[cfg(target_os = "macos")]
        let rc = unsafe {
            libc::renameatx_np(fd, src.as_ptr(), target, dst.as_ptr(), libc::RENAME_EXCL)
        };
        #[cfg(target_os = "linux")]
        let rc = unsafe {
            libc::renameat2(
                fd,
                src.as_ptr(),
                target,
                dst.as_ptr(),
                libc::RENAME_NOREPLACE,
            )
        };
        #[cfg(not(any(target_os = "macos", target_os = "linux")))]
        let rc = {
            ok(unsafe { libc::linkat(fd, src.as_ptr(), target, dst.as_ptr(), 0) })?;
            unsafe { libc::unlinkat(fd, src.as_ptr(), 0) }
        };
        ok(rc)?;
        into.0.sync_all()?;
        if fd != target {
            self.0.sync_all()?;
        }
        Ok(())
    }
    pub fn unlink(&self, name: &OsStr) -> io::Result<()> {
        ok(unsafe { libc::unlinkat(self.0.as_raw_fd(), c(name)?.as_ptr(), 0) })
    }
}

pub(super) fn open(path: &Path) -> io::Result<Handle> {
    // macOS exposes its system temporary roots through these two aliases.
    #[cfg(target_os = "macos")]
    let expanded = ["/var", "/tmp"]
        .into_iter()
        .find(|root| path.starts_with(root))
        .and_then(|_| path.strip_prefix("/").ok())
        .map(|p| Path::new("/private").join(p));
    #[cfg(target_os = "macos")]
    let path = expanded.as_deref().unwrap_or(path);
    let mut dir = Handle(File::open(if path.is_absolute() { "/" } else { "." })?);
    for part in path.components() {
        match part {
            Component::Normal(name) => {
                dir = Handle(dir.at(name, libc::O_RDONLY | libc::O_DIRECTORY)?)
            }
            Component::RootDir | Component::CurDir => (),
            _ => return Err(unsafe_entry()),
        }
    }
    Ok(dir)
}

pub(super) fn check(file: &File, dir: bool, private: bool) -> io::Result<String> {
    let m = file.metadata()?;
    if !crate::is_owned_by_current_user(&m)
        || (if dir {
            !m.is_dir()
        } else {
            !m.is_file() || m.nlink() != 1
        })
        || m.mode() & 0o400 == 0
        || m.mode() & 0o022 != 0
        || (private && m.mode() & 0o777 != if dir { 0o700 } else { 0o600 })
    {
        return Err(unsafe_entry());
    }
    Ok(format!("{}:{}:{:?}", m.dev(), m.ino(), m.created().ok()))
}

pub(super) fn key(file: &File) -> io::Result<String> {
    check(file, false, false)
}
