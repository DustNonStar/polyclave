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
    use std::os::unix::fs::OpenOptionsExt;
    let (Some(parent), Some(name)) = (root.parent(), root.file_name()) else {
        return Err(io::Error::from(io::ErrorKind::InvalidInput));
    };
    let parent_dir = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_DIRECTORY)
        .open(parent)?;
    remove_entries(parent_dir, parent.to_path_buf(), name.to_owned(), freed)
}

/// A directory above the one being emptied, without a descriptor for it.
#[cfg(unix)]
struct Above {
    id: (u64, u64),
    /// Its entries still to remove.
    left: Vec<std::ffi::OsString>,
    /// The child being emptied.
    child: std::ffi::CString,
    blocks: u64,
}

#[cfg(unix)]
fn directory_identity(dir: &std::fs::File) -> io::Result<(u64, u64)> {
    use std::os::unix::fs::MetadataExt;
    let meta = dir.metadata()?;
    Ok((meta.dev(), meta.ino()))
}

/// Walks without recursion and holds only the current directory open, so the
/// depth of the tree meets neither the descriptor limit nor the stack. The way
/// back up is `..`, checked against the directory the walk came from.
#[cfg(unix)]
fn remove_entries(
    mut dir: std::fs::File,
    mut path: std::path::PathBuf,
    name: std::ffi::OsString,
    freed: &mut u64,
) -> io::Result<()> {
    use std::os::{
        fd::{AsRawFd, FromRawFd},
        unix::ffi::OsStrExt,
    };
    let ok = |result: libc::c_int| {
        if result < 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(result)
        }
    };
    let open_at = |dir: &std::fs::File, name: &std::ffi::CStr| {
        let flags = libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC;
        // SAFETY: `dir` and `name` are live for the call.
        let fd = ok(unsafe { libc::openat(dir.as_raw_fd(), name.as_ptr(), flags) })?;
        // SAFETY: `fd` is new and owned here.
        Ok::<_, io::Error>(unsafe { std::fs::File::from_raw_fd(fd) })
    };
    let device = directory_identity(&dir)?.0;
    let mut add = |blocks: u64| *freed = freed.saturating_add(blocks.saturating_mul(512));
    let mut left = vec![name];
    let mut above: Vec<Above> = Vec::new();
    loop {
        let Some(name) = left.pop() else {
            let Some(parent) = above.pop() else {
                return Ok(());
            };
            let up = open_at(&dir, c"..")?;
            if directory_identity(&up)? != parent.id {
                return Err(io::Error::other("the tree changed during removal"));
            }
            dir = up;
            path.pop();
            // SAFETY: `dir` and the name are live for the call.
            ok(unsafe {
                libc::unlinkat(dir.as_raw_fd(), parent.child.as_ptr(), libc::AT_REMOVEDIR)
            })?;
            add(parent.blocks);
            left = parent.left;
            continue;
        };
        let c_name = std::ffi::CString::new(name.as_bytes())?;
        // SAFETY: an all-zero `stat` is a valid out-parameter, and `dir` and the
        // CString stay live across every call below.
        let mut stat: libc::stat = unsafe { std::mem::zeroed() };
        ok(unsafe {
            libc::fstatat(
                dir.as_raw_fd(),
                c_name.as_ptr(),
                &mut stat,
                libc::AT_SYMLINK_NOFOLLOW,
            )
        })?;
        let blocks = stat.st_blocks.max(0) as u64;
        if stat.st_mode & libc::S_IFMT != libc::S_IFDIR {
            // SAFETY: as above.
            ok(unsafe { libc::unlinkat(dir.as_raw_fd(), c_name.as_ptr(), 0) })?;
            if stat.st_nlink <= 1 {
                add(blocks);
            }
            continue;
        }
        if stat.st_dev as u64 != device {
            return Err(io::Error::other("another volume is mounted in the tree"));
        }
        if stat.st_mode & 0o700 != 0o700 {
            // SAFETY: as above.
            ok(unsafe {
                libc::fchmodat(
                    dir.as_raw_fd(),
                    c_name.as_ptr(),
                    (stat.st_mode & 0o7777) | 0o700,
                    libc::AT_SYMLINK_NOFOLLOW,
                )
            })?;
        }
        let child = open_at(&dir, &c_name)?;
        path.push(&name);
        // The listing only supplies names, and is closed before going down;
        // every change is relative to an open directory.
        let entries = std::fs::read_dir(&path)?
            .map(|entry| entry.map(|entry| entry.file_name()))
            .collect::<io::Result<Vec<_>>>()?;
        above.push(Above {
            id: directory_identity(&dir)?,
            left: std::mem::replace(&mut left, entries),
            child: c_name,
            blocks,
        });
        dir = child;
    }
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

#[cfg(all(test, unix))]
mod tests {
    /// The tree is deeper than the descriptor limit of the process that
    /// removes it. The limit is lowered in a child, not in the test process.
    #[test]
    fn a_tree_deeper_than_the_descriptor_limit_is_removed() {
        const ROOT: &str = "POLYCLAVE_TEST_DEEP_TREE";
        if let Some(root) = std::env::var_os(ROOT) {
            let mut freed = 0;
            super::remove_tree(root.as_ref(), &mut freed).unwrap();
            assert!(freed > 0);
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("root");
        let mut deepest = root.clone();
        for _ in 0..150 {
            deepest.push("d");
        }
        std::fs::create_dir_all(&deepest).unwrap();
        std::fs::write(deepest.join("file"), [1u8; 4096]).unwrap();
        std::fs::write(root.join("d/file"), [1u8; 4096]).unwrap();
        let output = std::process::Command::new("/bin/sh")
            .args(["-c", "ulimit -n 64 && exec \"$@\"", "sh"])
            .arg(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "tree::tests::a_tree_deeper_than_the_descriptor_limit_is_removed",
            ])
            .env(ROOT, &root)
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&output.stdout);
        assert!(
            output.status.success() && text.contains("1 passed"),
            "{text}{}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(!root.exists());
    }
}
