//! Removal of a host-owned build tree, and the volume identity that goes with it.

use std::{io, path::Path};

/// Deletes `root` and everything below it without following a link, and adds
/// the bytes freed to `freed`, also when it fails part of the way.
///
/// On Unix, bytes are allocated blocks, counted when the last name of a file
/// goes. Only directories get their permissions widened, so a hard link to a
/// file outside the tree keeps its mode. A mounted volume inside is refused.
#[cfg(unix)]
pub fn remove_tree(root: &Path, freed: &mut u64) -> io::Result<()> {
    use std::os::{
        fd::AsRawFd,
        unix::fs::{MetadataExt, OpenOptionsExt},
    };
    let (Some(parent), Some(name)) = (root.parent(), root.file_name()) else {
        return Err(io::Error::from(io::ErrorKind::InvalidInput));
    };
    let parent_dir = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_DIRECTORY)
        .open(parent)?;
    let device = parent_dir.metadata()?.dev();
    remove_at(parent_dir.as_raw_fd(), name, root, device as _, freed)
}

#[cfg(unix)]
fn remove_at(
    parent: std::os::fd::RawFd,
    name: &std::ffi::OsStr,
    path: &Path,
    device: libc::dev_t,
    freed: &mut u64,
) -> io::Result<()> {
    use std::os::{
        fd::{AsRawFd, FromRawFd, OwnedFd},
        unix::ffi::OsStrExt,
    };
    let c_name = std::ffi::CString::new(name.as_bytes())?;
    let ok = |result: libc::c_int| {
        if result < 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(result)
        }
    };
    // SAFETY: an all-zero `stat` is a valid out-parameter, and `parent` and the
    // CString stay live across every call below.
    let mut stat: libc::stat = unsafe { std::mem::zeroed() };
    ok(unsafe {
        libc::fstatat(
            parent,
            c_name.as_ptr(),
            &mut stat,
            libc::AT_SYMLINK_NOFOLLOW,
        )
    })?;
    let directory = stat.st_mode & libc::S_IFMT == libc::S_IFDIR;
    if directory {
        if stat.st_dev != device {
            return Err(io::Error::other("another volume is mounted in the tree"));
        }
        if stat.st_mode & 0o700 != 0o700 {
            ok(unsafe {
                libc::fchmodat(
                    parent,
                    c_name.as_ptr(),
                    (stat.st_mode & 0o7777) | 0o700,
                    libc::AT_SYMLINK_NOFOLLOW,
                )
            })?;
        }
        let flags = libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC;
        let fd = ok(unsafe { libc::openat(parent, c_name.as_ptr(), flags) })?;
        // SAFETY: `fd` is new and owned here.
        let dir = unsafe { OwnedFd::from_raw_fd(fd) };
        // The listing only supplies names; every change is relative to `dir`.
        for entry in std::fs::read_dir(path)? {
            let child = entry?.file_name();
            remove_at(dir.as_raw_fd(), &child, &path.join(&child), device, freed)?;
        }
    }
    let flag = if directory { libc::AT_REMOVEDIR } else { 0 };
    ok(unsafe { libc::unlinkat(parent, c_name.as_ptr(), flag) })?;
    if directory || stat.st_nlink <= 1 {
        *freed = freed.saturating_add((stat.st_blocks.max(0) as u64).saturating_mul(512));
    }
    Ok(())
}

/// Without block or link-count data, bytes are file lengths. The standard
/// library does not follow links or junctions.
#[cfg(not(unix))]
pub fn remove_tree(root: &Path, freed: &mut u64) -> io::Result<()> {
    fn length(path: &Path) -> u64 {
        let Ok(meta) = std::fs::symlink_metadata(path) else {
            return 0;
        };
        if meta.is_file() {
            return meta.len();
        }
        if !meta.is_dir() {
            return 0;
        }
        std::fs::read_dir(path).map_or(0, |entries| {
            entries.flatten().map(|e| length(&e.path())).sum()
        })
    }
    let before = length(root);
    let result = std::fs::remove_dir_all(root);
    *freed = freed.saturating_add(before.saturating_sub(length(root)));
    result
}

/// The volume's UUID. A macOS device number depends on the order in which
/// volumes were mounted, so it cannot identify a directory across a restart.
#[cfg(target_os = "macos")]
pub fn volume_uuid(path: &Path) -> io::Result<String> {
    use std::os::unix::ffi::OsStrExt;
    #[repr(C)]
    struct Reply {
        length: u32,
        uuid: [u8; 16],
    }
    let path = std::ffi::CString::new(path.as_os_str().as_bytes())?;
    // SAFETY: both structs are plain data; zero is a valid initial value.
    let mut request: libc::attrlist = unsafe { std::mem::zeroed() };
    request.bitmapcount = libc::ATTR_BIT_MAP_COUNT;
    request.volattr = libc::ATTR_VOL_INFO | libc::ATTR_VOL_UUID;
    let mut reply: Reply = unsafe { std::mem::zeroed() };
    // SAFETY: the path, request and reply outlive the call, and the size given
    // is the size of the reply buffer.
    let result = unsafe {
        libc::getattrlist(
            path.as_ptr(),
            (&mut request as *mut libc::attrlist).cast(),
            (&mut reply as *mut Reply).cast(),
            std::mem::size_of::<Reply>(),
            libc::FSOPT_NOFOLLOW,
        )
    };
    if result != 0 {
        return Err(io::Error::last_os_error());
    }
    if reply.length as usize != std::mem::size_of::<Reply>() || reply.uuid == [0; 16] {
        return Err(io::Error::other("volume identity unavailable"));
    }
    Ok(reply.uuid.iter().map(|b| format!("{b:02x}")).collect())
}
