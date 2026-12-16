//! Per-invocation files and launch policy for non-ACP, one-shot CLIs.
use super::*;
use std::ffi::OsString;

pub(super) struct Scratch(pub(super) PathBuf);

impl Scratch {
    pub(super) fn create(home: &FsPath) -> HubResult<Self> {
        let path = home.join(format!(".review-tmp-{}", uuid::Uuid::new_v4()));
        polyclave_os::create_private_dir(&path).map_err(|_| Error::NotStarted)?;
        Ok(Self(path))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        // Only this invocation's fresh directory, never the persistent login.
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub(super) fn environment(
    vendor: Vendor,
    home: &FsPath,
    scratch: &FsPath,
) -> HubResult<Vec<(OsString, OsString)>> {
    // Use the same platform, path and proxy allowlist as Worker launches, but
    // never their MCP credential, tool ports or writable workspace settings.
    let mut env = polyclave_adapters::base_environment();
    env.retain(|(key, _)| key != "TMP" && key != "TEMP" && key != "TMPDIR");
    for key in ["TMP", "TEMP", "TMPDIR"] {
        env.push((key.into(), scratch.as_os_str().to_owned()));
    }
    let home = home.as_os_str().to_owned();
    match vendor {
        Vendor::Codex => env.push(("CODEX_HOME".into(), home)),
        Vendor::Claude => {
            env.push(("CLAUDE_CONFIG_DIR".into(), home));
            env.push((
                "CLAUDE_SECURESTORAGE_CONFIG_DIR".into(),
                polyclave_adapters::claude_secure_storage_dir(),
            ));
            env.push(("CLAUDE_CODE_TMPDIR".into(), scratch.as_os_str().to_owned()));
            env.extend(polyclave_adapters::claude_auth_environment());
        }
        Vendor::Dsh => {
            env.push(("DSH_HOME".into(), home));
            env.push(("DSH_PERMISSION_MODE".into(), "read-only".into()));
        }
        _ => return Err(Error::Profile),
    }
    Ok(env)
}
