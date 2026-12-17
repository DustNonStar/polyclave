use super::*;
use crate::private_fs::unsafe_entry;
use std::fs::OpenOptions;
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Component, PathBuf};
use windows_sys::Win32::Security::Authorization::{GetSecurityInfo, SE_FILE_OBJECT};

// Retain non-delete-sharing handles for each component until the operation
// finishes. A reparse point (including a junction) is never a directory here.
pub(crate) struct Handle {
    path: PathBuf,
    directories: Vec<File>,
}

fn no_redirect(path: &Path, dir: bool) -> io::Result<File> {
    let file = OpenOptions::new()
        .access_mode(if dir {
            FILE_READ_ATTRIBUTES | READ_CONTROL
        } else {
            GENERIC_READ
        })
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS)
        .open(path)?;
    let m = info(&file)?;
    if m.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0
        || (m.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY != 0) != dir
    {
        return Err(unsafe_entry());
    }
    Ok(file)
}

pub(crate) fn open(path: &Path) -> io::Result<Handle> {
    let mut result = Handle {
        path: PathBuf::new(),
        directories: Vec::new(),
    };
    for part in std::path::absolute(path)?.components() {
        if let Component::ParentDir = part {
            return Err(unsafe_entry());
        }
        result.path.push(part.as_os_str());
        if let Component::Normal(_) = part {
            result.directories.push(no_redirect(&result.path, true)?);
        }
    }
    if result.directories.is_empty() {
        return Err(unsafe_entry());
    }
    Ok(result)
}

impl Handle {
    pub fn file(&self) -> &File {
        self.directories.last().expect("checked nonempty path")
    }
    pub fn mkdir(&self, name: &OsStr) -> io::Result<()> {
        create_private_dir(&self.path.join(name))
    }
    pub fn read(&self, name: &OsStr) -> io::Result<File> {
        no_redirect(&self.path.join(name), false)
    }
    pub fn create(&self, name: &OsStr) -> io::Result<File> {
        let sd = only_current_user()?;
        owned(unsafe {
            CreateFileW(
                w(self.path.join(name).as_os_str()).as_ptr(),
                GENERIC_WRITE | READ_CONTROL,
                0,
                &security_attributes(&sd),
                CREATE_NEW,
                FILE_ATTRIBUTE_NORMAL,
                null_mut(),
            )
        })
        .map(File::from)
    }
    pub fn publish(&self, temp: &OsStr, into: &Self, name: &OsStr) -> io::Result<()> {
        // MoveFileW fails if the destination already exists.
        ok(unsafe {
            MoveFileW(
                w(self.path.join(temp).as_os_str()).as_ptr(),
                w(into.path.join(name).as_os_str()).as_ptr(),
            )
        })
    }
    pub fn unlink(&self, name: &OsStr) -> io::Result<()> {
        std::fs::remove_file(self.path.join(name))
    }
}

fn info(file: &File) -> io::Result<BY_HANDLE_FILE_INFORMATION> {
    let mut info = unsafe { zeroed() };
    ok(unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) })?;
    Ok(info)
}

pub(crate) fn check(file: &File, dir: bool, private: bool) -> io::Result<String> {
    let m = info(file)?;
    if !dir && m.nNumberOfLinks != 1 {
        return Err(unsafe_entry());
    }
    let sd = only_current_user()?;
    let (mut owner, mut acl, mut security) = (null_mut(), null_mut(), null_mut());
    // SAFETY: descriptor and SID storage stays live through all checks;
    // GetSecurityInfo allocates the returned descriptor with LocalAlloc.
    unsafe {
        let code = GetSecurityInfo(
            file.as_raw_handle(),
            SE_FILE_OBJECT,
            OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
            &mut owner,
            null_mut(),
            &mut acl,
            null_mut(),
            &mut security,
        );
        if code != ERROR_SUCCESS {
            return Err(io::Error::from_raw_os_error(code as i32));
        }
        let _allocated = Local(security);
        let (mut expected, mut present, mut defaulted) = (null_mut(), 0, 0);
        ok(GetSecurityDescriptorDacl(
            sd.0,
            &mut present,
            &mut expected,
            &mut defaulted,
        ))?;
        let mut ace = null_mut();
        ok(GetAce(expected, 0, &mut ace))?;
        let allowed = &*ace.cast::<ACCESS_ALLOWED_ACE>();
        let sid = std::ptr::addr_of!(allowed.SidStart).cast_mut().cast();
        if owner.is_null() || acl.is_null() {
            return Err(unsafe_entry());
        }
        // New objects carry the token's default owner (TokenOwner), which
        // differs from the token user when running as an elevated
        // administrator; the private DACL still grants only the user SID.
        if EqualSid(owner, sid) == 0 && sid_string(owner)? != default_owner_sid()? {
            return Err(unsafe_entry());
        }
        if !private {
            // Inherited ACLs on vendor sources may also grant access to the
            // system and administrators, but not write access to other users.
            for index in 0..(*acl).AceCount {
                let mut entry = null_mut();
                ok(GetAce(acl, u32::from(index), &mut entry))?;
                let header = &*entry.cast::<ACE_HEADER>();
                if header.AceFlags & 0x08 != 0 || header.AceType == 1 {
                    continue; // inherit-only or access-denied ACE
                }
                if header.AceType != 0 {
                    return Err(unsafe_entry());
                }
                let grant = &*entry.cast::<ACCESS_ALLOWED_ACE>();
                let grantee = std::ptr::addr_of!(grant.SidStart).cast_mut().cast();
                if grant.Mask
                    & (GENERIC_WRITE
                        | GENERIC_ALL
                        | FILE_GENERIC_WRITE
                        | DELETE
                        | WRITE_DAC
                        | WRITE_OWNER
                        | FILE_DELETE_CHILD)
                    & !(READ_CONTROL | SYNCHRONIZE)
                    != 0
                    && EqualSid(grantee, sid) == 0
                    && IsWellKnownSid(grantee, WinLocalSystemSid) == 0
                    && IsWellKnownSid(grantee, WinBuiltinAdministratorsSid) == 0
                {
                    return Err(unsafe_entry());
                }
            }
        } else {
            // Only accept the private ACL shape created by only_current_user.
            if (*acl).AceCount != 1 {
                return Err(unsafe_entry());
            }
            let mut actual = null_mut();
            ok(GetAce(acl, 0, &mut actual))?;
            if (*actual.cast::<ACE_HEADER>()).AceSize != allowed.Header.AceSize
                || std::slice::from_raw_parts(actual.cast::<u8>(), allowed.Header.AceSize as usize)
                    != std::slice::from_raw_parts(ace.cast::<u8>(), allowed.Header.AceSize as usize)
            {
                return Err(unsafe_entry());
            }
        }
    }
    Ok(format!(
        "{}:{}:{}:{}:{}",
        m.dwVolumeSerialNumber,
        m.nFileIndexHigh,
        m.nFileIndexLow,
        m.ftCreationTime.dwHighDateTime,
        m.ftCreationTime.dwLowDateTime
    ))
}

pub(crate) fn link_count(file: &File) -> io::Result<u32> {
    Ok(info(file)?.nNumberOfLinks)
}

pub(crate) fn key(file: &File) -> io::Result<String> {
    let m = info(file)?;
    Ok(format!(
        "{}:{}:{}",
        m.dwVolumeSerialNumber, m.nFileIndexHigh, m.nFileIndexLow
    ))
}
