use std::ffi::OsString;

#[cfg(not(target_os = "macos"))]
pub fn command(_args: &[OsString]) -> i32 {
    eprintln!("Service management is unsupported on this operating system; macOS is required.");
    1
}

#[cfg(target_os = "macos")]
pub fn command(args: &[OsString]) -> i32 {
    match run(args) {
        Ok(()) => 0,
        Err(err) => {
            eprintln!("Service management failed: {err}");
            1
        }
    }
}

#[cfg(target_os = "macos")]
fn run(args: &[OsString]) -> std::io::Result<()> {
    use std::{io, path::PathBuf, process::Command};
    let action = args.first().and_then(|s| s.to_str()).unwrap_or("");
    if !matches!(action, "install" | "uninstall" | "status") {
        return Err(io::Error::other(
            "usage: service install|uninstall|status [--plist-dir <dir>] [--no-load]",
        ));
    }
    let mut dir = None;
    let mut no_load = false;
    let mut i = 1;
    while i < args.len() {
        if args[i] == "--plist-dir" && i + 1 < args.len() && dir.is_none() {
            i += 1;
            dir = Some(PathBuf::from(&args[i]));
        } else if args[i] == "--no-load" && !no_load {
            no_load = true;
        } else {
            return Err(io::Error::other("invalid service option"));
        }
        i += 1;
    }
    let dir = match dir {
        Some(dir) => dir,
        None => dirs::home_dir()
            .ok_or_else(|| io::Error::other("home directory unavailable"))?
            .join("Library/LaunchAgents"),
    };
    let path = dir.join("dev.polyclave.daemon.plist");
    if action == "status" {
        if path.is_file() {
            println!("Service installed: {}", path.display());
            return Ok(());
        }
        println!("Service not installed: {}", path.display());
        return Err(io::Error::other("service not installed"));
    }
    if action == "install" {
        std::fs::create_dir_all(&dir)?;
        let state = crate::state_dir()?;
        let log = state.join("daemon.log");
        match polyclave_os::write_private_file(&log, b"") {
            Ok(()) => (),
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {
                let meta = std::fs::symlink_metadata(&log)?;
                if !meta.file_type().is_file() {
                    return Err(io::Error::other("daemon log is not a regular file"));
                }
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(&log, std::fs::Permissions::from_mode(0o600))?;
            }
            Err(err) => return Err(err),
        }
        let exe = std::env::current_exe()?;
        let state_env = std::env::var("POLYCLAVE_STATE_DIR").ok();
        let port_env = std::env::var("POLYCLAVE_PORT").ok();
        let contents = plist(
            &exe.to_string_lossy(),
            &log.to_string_lossy(),
            state_env.as_deref(),
            port_env.as_deref(),
        );
        polyclave_os::write_private_file(&path, contents.as_bytes())?;
    }
    if !no_load {
        let status = Command::new("launchctl")
            .arg(if action == "install" {
                "load"
            } else {
                "unload"
            })
            .arg(&path)
            .status()?;
        if !status.success() {
            return Err(io::Error::other(format!("launchctl failed: {status}")));
        }
    }
    if action == "uninstall" {
        std::fs::remove_file(&path)?;
    }
    println!("Service {action} complete");
    Ok(())
}

#[cfg(any(target_os = "macos", test))]
fn escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

#[cfg(any(target_os = "macos", test))]
fn plist(exe: &str, log: &str, state: Option<&str>, port: Option<&str>) -> String {
    let mut env = String::new();
    for (key, value) in [("POLYCLAVE_STATE_DIR", state), ("POLYCLAVE_PORT", port)] {
        if let Some(value) = value {
            env.push_str(&format!(
                "<key>{key}</key><string>{}</string>",
                escape(value)
            ));
        }
    }
    format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\"><dict><key>Label</key><string>dev.polyclave.daemon</string><key>ProgramArguments</key><array><string>{}</string></array><key>RunAtLoad</key><true/><key>KeepAlive</key><dict><key>SuccessfulExit</key><false/></dict><key>EnvironmentVariables</key><dict>{env}</dict><key>StandardOutPath</key><string>{}</string><key>StandardErrorPath</key><string>{}</string></dict></plist>\n", escape(exe), escape(log), escape(log))
}

#[cfg(test)]
mod tests {
    #[test]
    fn service_plist_escapes_values() {
        let value = "a&<>\"'b";
        let xml = super::plist(value, value, Some(value), Some(value));
        assert_eq!(xml.matches("a&amp;&lt;&gt;&quot;&apos;b").count(), 5);
        assert!(!xml.contains(value));
    }
}
