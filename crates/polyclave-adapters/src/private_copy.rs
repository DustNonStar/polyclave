//! Host records live outside worker-writable homes. A record never grants
//! access by itself: the current handle and permissions must still match.
use super::Error;
use polyclave_os::private_fs::{file_identity, Dir};
use std::ffi::OsStr;
use std::io::{ErrorKind, Read, Write};
use std::path::Path;
use uuid::Uuid;

pub(crate) fn bind(state: &Path, key: &str, dir: &Dir) -> Result<(), Error> {
    let registry = Dir::ensure(&state.join("private-copies"))?;
    let key = OsStr::new(key);
    let read = || registry.read(key, true);
    let file = match read() {
        Ok(file) => file,
        Err(e) if e.kind() == ErrorKind::NotFound => {
            let temp = format!("{}.tmp", Uuid::new_v4());
            match registry.write_new(key, OsStr::new(&temp), |out| {
                out.write_all(dir.identity().as_bytes())
            }) {
                Ok(()) => return Ok(dir.verify()?),
                Err(e) if e.kind() == ErrorKind::AlreadyExists => read()?,
                Err(e) => return Err(e.into()),
            }
        }
        Err(e) => return Err(e.into()),
    };
    let mut record = String::new();
    file.take(512).read_to_string(&mut record)?;
    if record != dir.identity() {
        return Err(Error::PrivateHome);
    }
    Ok(dir.verify()?)
}

pub(crate) fn open_source(path: &Path) -> Result<std::fs::File, Error> {
    let dir = Dir::source(path.parent().ok_or(Error::Invalid)?)?;
    Ok(dir.read(path.file_name().ok_or(Error::Invalid)?, false)?)
}

pub(crate) fn copy_missing(src: &Path, dst: &Path) -> Result<u64, Error> {
    let dir = Dir::private(dst.parent().ok_or(Error::Invalid)?)?;
    let name = dst.file_name().ok_or(Error::Invalid)?;
    let parent = Dir::source(src.parent().ok_or(Error::Invalid)?)?;
    let src_name = src.file_name().ok_or(Error::Invalid)?;
    copy_open(&parent, src_name, &dir, name)
}

pub(crate) fn copy_open(
    parent: &Dir,
    src_name: &OsStr,
    dir: &Dir,
    name: &OsStr,
) -> Result<u64, Error> {
    match dir.read(name, true) {
        Ok(_) => return Ok(0),
        Err(e) if e.kind() == ErrorKind::NotFound => (),
        Err(e) => return Err(e.into()),
    }
    let mut source = parent.read(src_name, false)?;
    let id = file_identity(&source)?;
    let before = source.metadata()?;
    let temp = format!("{}.tmp", Uuid::new_v4());
    dir.write_new(name, OsStr::new(&temp), |out| {
        let count = std::io::copy(&mut Read::by_ref(&mut source).take(before.len()), out)?;
        let current = parent.read(src_name, false)?;
        let after = current.metadata()?;
        if count != before.len()
            || before.len() != after.len()
            || before.modified()? != after.modified()?
            || file_identity(&current)? != id
        {
            return Err(std::io::Error::other("session changed while copying"));
        }
        Ok(())
    })?;
    Ok(before.len())
}
