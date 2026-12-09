use serde_json::{json, Value};
use std::{
    ffi::OsString,
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};

const USAGE: &str = "usage: polyclaved setup [--client claude|codex|all] [--label <label>] [--dry-run] [--yes] [--claude-config <path>] [--codex-config <path>]";

struct Options {
    client: String,
    label: String,
    dry: bool,
    yes: bool,
    claude: Option<PathBuf>,
    codex: Option<PathBuf>,
}

fn parse(args: &[OsString]) -> Result<Option<Options>, String> {
    let mut o = Options {
        client: "all".into(),
        label: "MCP lead".into(),
        dry: false,
        yes: false,
        claude: None,
        codex: None,
    };
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.to_str() {
            Some("--help" | "-h") => return Ok(None),
            Some("--dry-run") => o.dry = true,
            Some("--yes") => o.yes = true,
            Some("--client" | "--label" | "--claude-config" | "--codex-config") => {
                let value = it
                    .next()
                    .ok_or_else(|| format!("{} requires a value", arg.to_string_lossy()))?;
                match arg.to_str().unwrap() {
                    "--client" => o.client = value.to_str().ok_or("invalid client")?.into(),
                    "--label" => o.label = value.to_str().ok_or("invalid label")?.into(),
                    "--claude-config" => o.claude = Some(value.into()),
                    _ => o.codex = Some(value.into()),
                }
            }
            _ => return Err(USAGE.into()),
        }
    }
    if !["all", "claude", "codex"].contains(&o.client.as_str()) {
        return Err("invalid client".into());
    }
    Ok(Some(o))
}

fn home() -> Result<PathBuf, String> {
    let key = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    std::env::var_os(key)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .ok_or_else(|| format!("{key} is not set"))
}

fn read(path: &Path, missing: &str) -> Result<String, String> {
    match fs::read_to_string(path) {
        Ok(s) => Ok(s),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(missing.into()),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

fn claude_config(input: &str, config: &Value) -> Result<String, String> {
    let mut value: Value =
        serde_json::from_str(input).map_err(|e| format!("invalid Claude JSON: {e}"))?;
    let root = value
        .as_object_mut()
        .ok_or("Claude JSON must be an object")?;
    let servers = root
        .entry("mcpServers")
        .or_insert_with(|| json!({}))
        .as_object_mut()
        .ok_or("Claude mcpServers must be an object")?;
    servers.insert("polyclave".into(), config.clone());
    Ok(format!(
        "{}\n",
        serde_json::to_string_pretty(&value).map_err(|e| e.to_string())?
    ))
}

fn codex_config(input: &str, config: &Value) -> String {
    let mut result = String::new();
    let mut skip = false;
    let mut multiline = None;
    for line in input.split_inclusive('\n') {
        let trimmed = line.trim();
        if multiline.is_none() && trimmed.starts_with('[') && !trimmed.starts_with("[[") {
            if let Some(end) = trimmed.find(']') {
                let parts: Vec<_> = trimmed[1..end]
                    .split('.')
                    .map(|s| s.trim().trim_matches('"').trim_matches('\''))
                    .collect();
                skip = parts == ["mcp_servers", "polyclave"]
                    || parts == ["mcp_servers", "polyclave", "env"];
            }
        } else if multiline.is_none() && trimmed.starts_with("[[") {
            skip = false;
        }
        multiline = multiline_state(line, multiline);
        if !skip || trimmed.starts_with('#') {
            result.push_str(line);
        }
    }
    if !result.is_empty() && !result.ends_with('\n') {
        result.push('\n');
    }
    let quote = |s: &str| serde_json::to_string(s).expect("string serialization");
    result.push_str(&format!("[mcp_servers.polyclave]\ncommand = {}\nargs = [\"mcp-lead\"]\n\n[mcp_servers.polyclave.env]\n", quote(config["command"].as_str().unwrap())));
    for (key, value) in config["env"].as_object().unwrap() {
        result.push_str(&format!("{key} = {}\n", quote(value.as_str().unwrap())));
    }
    result
}

fn multiline_state(line: &str, mut multi: Option<u8>) -> Option<u8> {
    let bytes = line.as_bytes();
    let mut i = 0;
    let mut single = None;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'\\' && (multi == Some(b'"') || single == Some(b'"')) {
            i += 2;
            continue;
        }
        if let Some(quote) = multi {
            if bytes.get(i..i + 3) == Some(&[quote, quote, quote]) {
                multi = None;
                i += 3;
                continue;
            }
        } else if let Some(quote) = single {
            if b == quote {
                single = None;
            }
        } else if b == b'#' {
            break;
        } else if b == b'"' || b == b'\'' {
            if bytes.get(i..i + 3) == Some(&[b, b, b]) {
                multi = Some(b);
                i += 3;
                continue;
            }
            single = Some(b);
        }
        i += 1;
    }
    multi
}

fn private_parents(path: &Path) -> io::Result<()> {
    if path.as_os_str().is_empty() || path.is_dir() {
        return Ok(());
    }
    if let Some(parent) = path.parent() {
        private_parents(parent)?;
    }
    match polyclave_os::create_private_dir(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists && path.is_dir() => Ok(()),
        Err(e) => Err(e),
    }
}

fn atomic_write(path: &Path, data: &str) -> io::Result<()> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    private_parents(parent)?;
    let temp = parent.join(format!(".polyclave-{}.tmp", uuid::Uuid::new_v4()));
    let result = polyclave_os::write_private_file(&temp, data.as_bytes())
        .and_then(|()| fs::rename(&temp, path));
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}

fn run(args: &[OsString]) -> Result<(), String> {
    let Some(o) = parse(args)? else {
        println!("{USAGE}");
        return Ok(());
    };
    let claude = if o.client != "codex" {
        Some(match o.claude {
            Some(p) => p,
            None => home()?.join(".claude.json"),
        })
    } else {
        None
    };
    let codex = if o.client != "claude" {
        Some(match o.codex {
            Some(p) => p,
            None => home()?.join(".codex").join("config.toml"),
        })
    } else {
        None
    };
    if claude.is_some() && claude == codex {
        return Err("config paths must differ".into());
    }
    let c = claude.as_deref().map(|p| read(p, "{}")).transpose()?;
    let d = codex.as_deref().map(|p| read(p, "")).transpose()?;
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let port = std::env::var("POLYCLAVE_PORT").ok();
    let state = std::env::var("POLYCLAVE_STATE_DIR").ok();
    let make = |token: &str| {
        crate::lead_mcp::mcp_setup_config(
            &exe.to_string_lossy(),
            token,
            port.as_deref(),
            state.as_deref(),
        )
    };
    let preview = make("<redacted>");
    if let (Some(path), Some(input)) = (&claude, &c) {
        claude_config(input, &preview)?;
        println!(
            "--- {}\n+++ {}\n+ mcpServers.polyclave: {}",
            path.display(),
            path.display(),
            preview
        );
    }
    if let Some(path) = &codex {
        println!(
            "--- {}\n+++ {}\n+ [mcp_servers.polyclave]\n+ {}",
            path.display(),
            path.display(),
            preview
        );
    }
    if o.dry {
        return Ok(());
    }
    if !o.yes {
        print!("Apply these changes? [y/N] ");
        io::stdout().flush().map_err(|e| e.to_string())?;
        let mut answer = String::new();
        io::stdin()
            .read_line(&mut answer)
            .map_err(|e| e.to_string())?;
        if !matches!(answer.trim().to_ascii_lowercase().as_str(), "y" | "yes") {
            return Err("changes declined".into());
        }
    }
    if let (Some(path), Some(original)) = (&claude, &c) {
        if read(path, "{}")? != *original {
            return Err(format!("{} changed during setup", path.display()));
        }
    }
    if let (Some(path), Some(original)) = (&codex, &d) {
        if read(path, "")? != *original {
            return Err(format!("{} changed during setup", path.display()));
        }
    }
    let state_path = crate::state_dir().map_err(|e| e.to_string())?;
    let store = polyclave_store::Store::open(state_path.join("polyclave.sqlite"))
        .map_err(|e| e.to_string())?;
    let (_, token) = store
        .issue_local_cli_device_token(&o.label)
        .map_err(|e| e.to_string())?;
    let config = make(&token);
    if let (Some(path), Some(input)) = (&claude, &c) {
        atomic_write(path, &claude_config(input, &config)?)
            .map_err(|e| format!("{}: {e}", path.display()))?;
    }
    if let (Some(path), Some(input)) = (&codex, &d) {
        atomic_write(path, &codex_config(input, &config))
            .map_err(|e| format!("{}: {e}", path.display()))?;
    }
    Ok(())
}

pub fn command(args: &[OsString]) -> i32 {
    match run(args) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("polyclaved setup: {e}");
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn codex_escapes_windows_paths_and_preserves_other_sections() {
        let config = crate::lead_mcp::mcp_setup_config(
            "C:\\Program Files\\\"tool\"",
            "placeholder",
            None,
            None,
        );
        let input = "# hello\n[mcp_servers.other]\ncommand = \"unchanged\"\n";
        let first = codex_config(input, &config);
        assert!(first.starts_with(input));
        assert!(first.contains(r#"C:\\Program Files\\\"tool\""#));
        assert_eq!(first, codex_config(&first, &config));
    }
    #[test]
    fn claude_rejects_bad_input() {
        assert!(claude_config("{bad", &json!({})).is_err());
        assert!(claude_config("[]", &json!({})).is_err());
        assert!(claude_config(r#"{"mcpServers":1}"#, &json!({})).is_err());
    }
    #[test]
    fn codex_preserves_header_like_text_inside_multiline_strings() {
        let input = "notes = \"\"\"\n[mcp_servers.polyclave]\nkeep me\n\"\"\"\n";
        let config = crate::lead_mcp::mcp_setup_config("tool", "placeholder", None, None);
        assert!(codex_config(input, &config).starts_with(input));
    }
}
