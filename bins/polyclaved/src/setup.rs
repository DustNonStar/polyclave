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

fn state_dir_path() -> Result<PathBuf, String> {
    if let Some(p) = std::env::var_os("POLYCLAVE_STATE_DIR") {
        Ok(PathBuf::from(p))
    } else {
        dirs::data_local_dir()
            .ok_or_else(|| "no local data directory".into())
            .map(|p| p.join("polyclave"))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TokenState {
    Valid,
    Revoked,
}

fn check_token_state(
    device: Option<polyclave_proto::PairedDeviceDto>,
    label: &str,
) -> Result<TokenState, String> {
    match device {
        Some(d)
            if d.peer_identity.is_none()
                && d.client_kind == polyclave_proto::ClientKind::Cli
                && d.label == label.trim() =>
        {
            if d.revoked_at.is_none() {
                Ok(TokenState::Valid)
            } else {
                Ok(TokenState::Revoked)
            }
        }
        _ => Err(CONFLICT.into()),
    }
}

fn home() -> Result<PathBuf, String> {
    let key = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    std::env::var_os(key)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .ok_or_else(|| format!("{key} is not set"))
}

fn read(path: &Path) -> Result<Option<String>, String> {
    let blocked = || {
        format!(
            "{}: expected a regular, privately owned config, not a link",
            path.display()
        )
    };
    for parent in path.ancestors().skip(1) {
        // macOS exposes its system temp directories through these two aliases.
        #[cfg(target_os = "macos")]
        if parent == Path::new("/tmp") || parent == Path::new("/var") {
            continue;
        }
        if parent.is_symlink() {
            return Err(blocked());
        }
    }
    match fs::symlink_metadata(path) {
        Ok(meta) => {
            if !meta.is_file() || !polyclave_os::is_owned_by_current_user(&meta) {
                return Err(blocked());
            }
            #[cfg(unix)]
            {
                use std::os::unix::fs::MetadataExt;
                if meta.nlink() != 1 {
                    return Err(blocked());
                }
            }
            fs::read_to_string(path)
                .map(Some)
                .map_err(|e| e.to_string())
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.to_string()),
    }
}

const CONFLICT: &str =
    "existing Polyclave entry is not an unmodified setup entry; original preserved";
const BAD_JSON: &str = "invalid or ambiguous Claude JSON; original preserved";
const BAD_TOML: &str = "invalid or unsupported Codex TOML; original preserved";

// Find just the member's byte range. Never round-trip unrelated user values
// through serde_json::Value (e.g. large integers can lose precision).
fn json_member<'a>(input: &'a str, key: &str) -> Result<Option<&'a str>, String> {
    let mut rest = input.trim().strip_prefix('{').ok_or(BAD_JSON)?.trim_start();
    let mut found = None;
    while !rest.starts_with('}') {
        let mut keys = serde_json::Deserializer::from_str(rest).into_iter::<String>();
        let name = keys.next().ok_or(BAD_JSON)?.map_err(|_| BAD_JSON)?;
        rest = rest[keys.byte_offset()..]
            .trim_start()
            .strip_prefix(':')
            .ok_or(BAD_JSON)?
            .trim_start();
        let mut values =
            serde_json::Deserializer::from_str(rest).into_iter::<serde::de::IgnoredAny>();
        values.next().ok_or(BAD_JSON)?.map_err(|_| BAD_JSON)?;
        if name == key && found.replace(&rest[..values.byte_offset()]).is_some() {
            return Err(BAD_JSON.into());
        }
        rest = rest[values.byte_offset()..].trim_start();
        if let Some(next) = rest.strip_prefix(',') {
            rest = next.trim_start();
        }
    }
    Ok(found)
}

fn json_insert(input: &str, object: &str, key: &str, value: &Value) -> String {
    let start = object.as_ptr() as usize - input.as_ptr() as usize + object.find('{').unwrap() + 1;
    let comma = if input[start..].trim_start().starts_with('}') {
        ""
    } else {
        ","
    };
    let mut output = input.to_owned();
    output.insert_str(start, &format!("\"{key}\":{value}{comma}"));
    output
}

#[cfg(test)]
fn claude_config(input: &str, config: &Value) -> Result<Edit, String> {
    claude_config_with(input, config, None)
}

fn claude_config_with(
    input: &str,
    config: &Value,
    fresh_token: Option<&str>,
) -> Result<Edit, String> {
    serde_json::from_str::<serde::de::IgnoredAny>(input).map_err(|_| BAD_JSON)?;
    let Some(servers) = json_member(input, "mcpServers")? else {
        return Ok(Edit::new(json_insert(
            input,
            input,
            "mcpServers",
            &json!({"polyclave":config}),
        )));
    };
    let Some(entry) = json_member(servers, "polyclave")? else {
        return Ok(Edit::new(json_insert(input, servers, "polyclave", config)));
    };
    let old: Value = serde_json::from_str(entry).map_err(|_| BAD_JSON)?;
    // Refuse ambiguous/edited entries, including duplicated or custom keys.
    let canonical = serde_json::to_string_pretty(&old).map_err(|_| BAD_JSON)?;
    let compact = old.to_string();
    if entry != compact
        && !entry
            .lines()
            .map(str::trim_start)
            .eq(canonical.lines().map(str::trim_start))
    {
        return Err(CONFLICT.into());
    }
    let start = entry.as_ptr() as usize - input.as_ptr() as usize;
    replace_managed(
        input,
        start..start + entry.len(),
        &old,
        config,
        Value::to_string,
        fresh_token,
    )
}

fn codex_block(config: &Value) -> String {
    let mut block = format!("[mcp_servers.polyclave]\ncommand = {}\nargs = [\"mcp-lead\"]\n\n[mcp_servers.polyclave.env]\n", config["command"]);
    for (key, value) in config["env"].as_object().unwrap() {
        block.push_str(&format!("{key} = {value}\n"));
    }
    block
}

struct Edit {
    output: String,
    existing: Option<String>,
}

impl Edit {
    fn new(output: String) -> Self {
        Self {
            output,
            existing: None,
        }
    }
}

// Structure alone is not proof of ownership. The caller additionally checks
// the old device against the selected store before authorizing any rewrite.
fn replace_managed(
    input: &str,
    range: std::ops::Range<usize>,
    old: &Value,
    config: &Value,
    render: fn(&Value) -> String,
    fresh_token: Option<&str>,
) -> Result<Edit, String> {
    let env = &old["env"];
    let token = env["POLYCLAVE_TOKEN"].as_str().ok_or(CONFLICT)?;
    let command = old["command"].as_str().ok_or(CONFLICT)?;
    let expected = crate::lead_mcp::mcp_setup_config(
        command,
        token,
        env["POLYCLAVE_PORT"].as_str(),
        env["POLYCLAVE_STATE_DIR"].as_str(),
    );
    if old != &expected || env["POLYCLAVE_STATE_DIR"] != config["env"]["POLYCLAVE_STATE_DIR"] {
        return Err(CONFLICT.into());
    }
    let mut desired = config.clone();
    if let Some(new_token) = fresh_token {
        desired["env"]["POLYCLAVE_TOKEN"] = json!(new_token);
    } else {
        desired["env"]["POLYCLAVE_TOKEN"] = json!(token);
    }
    let mut output = input.to_owned();
    if old != &desired {
        if !matches!(
            Path::new(command).file_stem().and_then(|s| s.to_str()),
            Some("polyclaved")
        ) || token.len() != 64
            || !token.bytes().all(|c| c.is_ascii_hexdigit())
        {
            return Err(CONFLICT.into());
        }
        output.replace_range(range, &render(&desired));
    }
    Ok(Edit {
        output,
        existing: Some(token.to_owned()),
    })
}

// JSON is only a subset check for simple literals. Escaped slashes and
// surrogate pairs are valid JSON but invalid TOML string escapes.
fn check_escapes(s: &str) -> Result<(), String> {
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\\' {
            let tail = &bytes[i + 1..];
            if matches!(tail, [b'/', ..] | [b'u', b'd'|b'D', b'8'..=b'9' | b'A'..=b'F' | b'a'..=b'f', ..])
            {
                return Err(BAD_TOML.into());
            }
            i += 1;
        }
        i += 1;
    }
    Ok(())
}

// Deliberately bounded subset: a standalone assignment per line, simple
// multiline strings, and table headers. Reject ambiguous shapes before writing
// rather than deleting a section by scanning for its end.
fn key_path(mut rest: &str) -> Result<(Vec<String>, &str), String> {
    let mut keys = vec![];
    loop {
        rest = rest.trim_start();
        let key = if let Some(s) = rest.strip_prefix('\'') {
            let (key, tail) = s.split_once('\'').ok_or(BAD_TOML)?;
            rest = tail;
            key.to_string()
        } else if rest.starts_with('"') {
            let mut strings = serde_json::Deserializer::from_str(rest).into_iter::<String>();
            let key = strings.next().ok_or(BAD_TOML)?.map_err(|_| BAD_TOML)?;
            check_escapes(&rest[..strings.byte_offset()])?;
            rest = &rest[strings.byte_offset()..];
            key
        } else {
            let len = rest
                .bytes()
                .take_while(|b| b.is_ascii_alphanumeric() || b"_-".contains(b))
                .count();
            if len == 0 {
                return Err(BAD_TOML.into());
            }
            let key = rest[..len].to_owned();
            rest = &rest[len..];
            key
        };
        keys.push(key);
        rest = rest.trim_start();
        match rest.strip_prefix('.') {
            Some(s) => rest = s,
            None => return Ok((keys, rest)),
        }
    }
}

fn end_line(rest: &str) -> Result<(), String> {
    if rest.trim().is_empty() || rest.trim_start().starts_with('#') {
        Ok(())
    } else {
        Err(BAD_TOML.into())
    }
}

fn codex_entry(input: &str) -> Result<Option<(usize, Value)>, String> {
    use std::collections::HashSet;
    let mut tables = HashSet::<Vec<String>>::new();
    let mut arrays = HashSet::<Vec<String>>::new();
    let mut keys = HashSet::<Vec<String>>::new();
    let mut scope = vec![];
    let mut entry = json!({"env":{}});
    let mut start = None;
    let mut multiline: Option<&str> = None;
    let mut pos = 0;
    for raw in input.split_inclusive('\n') {
        let offset = pos;
        pos += raw.len();
        if raw
            .trim_end_matches(['\n', '\r'])
            .bytes()
            .any(|b| b < b' ' && b != b'\t' || b == 0x7f)
        {
            return Err(BAD_TOML.into());
        }
        let line = raw.trim();
        if let Some(quote) = multiline {
            if quote.starts_with('"') && raw.contains('\\') {
                return Err(BAD_TOML.into());
            }
            if let Some((_, tail)) = raw.split_once(quote) {
                end_line(tail)?;
                multiline = None;
            }
            continue;
        }
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') {
            let array = line.starts_with("[[");
            let (path, rest) = key_path(&line[if array { 2 } else { 1 }..])?;
            end_line(
                rest.strip_prefix(if array { "]]" } else { "]" })
                    .ok_or(BAD_TOML)?,
            )?;
            if path[0] == "mcp_servers"
                && (path.len() == 1 && array || path.get(1).is_some_and(|s| s == "polyclave"))
            {
                if array {
                    return Err(CONFLICT.into());
                }
                match line {
                    "[mcp_servers.polyclave]" => start = Some(offset),
                    "[mcp_servers.polyclave.env]" if start.is_some() => {}
                    _ => return Err(CONFLICT.into()),
                }
            }
            if (1..=path.len()).any(|n| keys.contains(&path[..n])) || tables.contains(&path) {
                return Err(BAD_TOML.into());
            }
            if array {
                if !arrays.contains(&path)
                    && tables.iter().chain(&arrays).any(|t| t.starts_with(&path))
                {
                    return Err(BAD_TOML.into());
                }
                arrays.insert(path.clone());
                keys.retain(|key| !key.starts_with(&path));
                tables.retain(|key| !key.starts_with(&path));
            } else if arrays.contains(&path) || !tables.insert(path.clone()) {
                return Err(BAD_TOML.into());
            }
            scope = path;
            continue;
        }
        let (parts, rest) = key_path(line)?;
        if parts.len() != 1 {
            return Err(BAD_TOML.into());
        }
        let key = &parts[0];
        let mut path = scope.clone();
        path.push(key.clone());
        if path == ["mcp_servers"]
            || path == ["mcp_servers", "polyclave"]
            || tables.iter().chain(&arrays).any(|t| t.starts_with(&path))
            || !keys.insert(path)
        {
            return Err(BAD_TOML.into());
        }
        let value = rest.strip_prefix('=').ok_or(BAD_TOML)?.trim_start();
        let target =
            scope == ["mcp_servers", "polyclave"] || scope == ["mcp_servers", "polyclave", "env"];
        if !target && matches!(value, "\"\"\"" | "'''") {
            multiline = Some(value);
            continue;
        }
        if !target {
            if let Some(quoted) = value.strip_prefix('\'') {
                let (_, tail) = quoted.split_once('\'').ok_or(BAD_TOML)?;
                end_line(tail)?;
                continue;
            }
        }
        let mut values = serde_json::Deserializer::from_str(value).into_iter::<Value>();
        let item = values.next().ok_or(BAD_TOML)?.map_err(|_| BAD_TOML)?;
        end_line(&value[values.byte_offset()..])?;
        check_escapes(&value[..values.byte_offset()])?;
        if item.is_number()
            && !item.is_i64()
            && !value[..values.byte_offset()].contains(['.', 'E', 'e'])
        {
            return Err(BAD_TOML.into());
        }
        if item.is_null()
            || item.is_object()
            || (item.is_array() && !item.as_array().unwrap().iter().all(Value::is_string))
        {
            return Err(BAD_TOML.into());
        }
        if target {
            if scope.len() == 2 {
                entry[key] = item;
            } else {
                entry["env"][key] = item;
            }
        }
    }
    if multiline.is_some() {
        return Err(BAD_TOML.into());
    }
    Ok(start.map(|offset| (offset, entry)))
}

#[cfg(test)]
fn codex_config(input: &str, config: &Value) -> Result<Edit, String> {
    codex_config_with(input, config, None)
}

fn codex_config_with(
    input: &str,
    config: &Value,
    fresh_token: Option<&str>,
) -> Result<Edit, String> {
    let edit = if let Some((start, old)) = codex_entry(input)? {
        if !old["env"].is_object() {
            return Err(CONFLICT.into());
        }
        let original = codex_block(&old);
        if !input[start..].starts_with(&original) {
            return Err(CONFLICT.into());
        }
        replace_managed(
            input,
            start..start + original.len(),
            &old,
            config,
            codex_block,
            fresh_token,
        )?
    } else {
        let separator = if input.is_empty() || input.ends_with('\n') {
            ""
        } else {
            "\n"
        };
        Edit::new(format!("{input}{separator}{}", codex_block(config)))
    };
    let (_, check) = codex_entry(&edit.output)?.ok_or(BAD_TOML)?;
    let mut expected = config.clone();
    if let Some(new_token) = fresh_token {
        if edit.existing.is_some() {
            expected["env"]["POLYCLAVE_TOKEN"] = json!(new_token);
        }
    } else if let Some(existing) = &edit.existing {
        expected["env"]["POLYCLAVE_TOKEN"] = json!(existing);
    }
    if check != expected {
        return Err(BAD_TOML.into());
    }
    Ok(edit)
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
    let mut plans = vec![];
    for (path, is_codex) in [(claude, false), (codex, true)] {
        let Some(path) = path else { continue };
        let original = read(&path)?;
        let empty = if is_codex { "" } else { "{}" };
        let input = original.as_deref().unwrap_or(empty);
        let render = if is_codex {
            codex_config_with
        } else {
            claude_config_with
        };
        let edit =
            render(input, &preview, None).map_err(|msg| format!("{}: {msg}", path.display()))?;
        let token_state = if let Some(token) = &edit.existing {
            let db_path = state_dir_path()?.join("polyclave.sqlite");
            let device = polyclave_store::Store::inspect_device_token_at(&db_path, token)
                .map_err(|e| format!("{}: {e}", path.display()))?;
            Some(
                check_token_state(device, &o.label)
                    .map_err(|msg| format!("{}: {msg}", path.display()))?,
            )
        } else {
            None
        };
        let needs_fresh_token = matches!(token_state, None | Some(TokenState::Revoked));
        if edit.output == input && !needs_fresh_token {
            println!("{}: Polyclave entry unchanged", path.display());
            continue;
        }
        let action = match token_state {
            Some(TokenState::Revoked) => "update (replace revoked token)",
            Some(TokenState::Valid) => "update (pending ownership check)",
            None => "add",
        };
        let shown = if is_codex {
            codex_block(&preview)
        } else {
            format!("mcpServers.polyclave: {preview}")
        };
        println!(
            "--- {}\n+++ {}\n+ {action}: {shown}",
            path.display(),
            path.display()
        );
        plans.push((path, original, render, edit, empty, token_state));
    }
    if o.dry || plans.is_empty() {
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
    let unchanged = |path: &Path, original: &Option<String>| {
        if read(path)? != *original {
            return Err(format!("{} changed during setup", path.display()));
        }
        Ok(())
    };
    for (path, original, _, _, _, _) in &plans {
        unchanged(path, original)?;
    }
    let state_path = crate::state_dir().map_err(|e| e.to_string())?;
    let store = polyclave_store::Store::open(state_path.join("polyclave.sqlite"))
        .map_err(|e| e.to_string())?;
    for (path, _, _, edit, _, expected_state) in &plans {
        if let (Some(token), Some(expected)) = (&edit.existing, expected_state) {
            let device = store
                .inspect_device_token(token)
                .map_err(|e| e.to_string())?;
            let actual = check_token_state(device, &o.label)?;
            if actual != *expected {
                return Err(format!(
                    "{}: device token changed during setup",
                    path.display()
                ));
            }
        }
    }
    // A new target or an owned revoked entry gets a fresh credential.
    // A valid owned entry retains its own.
    let issued = plans
        .iter()
        .any(|(_, _, _, _, _, state)| matches!(state, None | Some(TokenState::Revoked)))
        .then(|| store.issue_local_cli_device_token(&o.label))
        .transpose()
        .map_err(|e| e.to_string())?;
    let apply = || -> Result<(), String> {
        let mut outputs = vec![];
        for (path, original, render, edit, empty, token_state) in &plans {
            let data = match token_state {
                Some(TokenState::Valid) => edit.output.clone(),
                Some(TokenState::Revoked) => {
                    let fresh = issued.as_ref().unwrap().1.as_str();
                    let config = make(fresh);
                    render(original.as_deref().unwrap_or(empty), &config, Some(fresh))?.output
                }
                None => {
                    let config = make(&issued.as_ref().unwrap().1);
                    render(original.as_deref().unwrap_or(empty), &config, None)?.output
                }
            };
            if *empty == "{}" {
                serde_json::from_str::<serde::de::IgnoredAny>(&data).map_err(|_| BAD_JSON)?;
            }
            outputs.push((path, original, data));
        }
        for (path, original, _) in &outputs {
            if let Some(previous) = original {
                let backup =
                    path.with_file_name(format!(".polyclave-{}.bak", uuid::Uuid::new_v4()));
                polyclave_os::write_private_file(&backup, previous.as_bytes())
                    .map_err(|e| format!("{}: backup failed: {e}", path.display()))?;
                println!("{}: backup {}", path.display(), backup.display());
            }
        }
        for (index, (path, original, data)) in outputs.iter().enumerate() {
            let write = unchanged(path, original)
                .and_then(|()| atomic_write(path, data).map_err(|e| e.to_string()));
            if let Err(e) = write {
                for (done, before, after) in outputs[..index].iter().rev() {
                    let restored = read(done).is_ok_and(|s| s.as_ref() == Some(after))
                        && match before {
                            Some(old) => atomic_write(done, old),
                            None => fs::remove_file(done),
                        }
                        .is_ok();
                    if !restored {
                        eprintln!(
                            "{}: could not roll back safely; check the backup",
                            done.display()
                        );
                    }
                }
                return Err(format!("{}: {e}", path.display()));
            }
            println!("{}: applied", path.display());
        }
        Ok(())
    };
    let result = apply();
    if let (Err(_), Some((device, _))) = (&result, issued) {
        if store.revoke_paired_device(&device.id).is_err() {
            eprintln!("could not revoke the new CLI device; check paired devices");
        }
    }
    result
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
        let first = codex_config(input, &config).unwrap().output;
        assert!(first.starts_with(input));
        assert!(first.contains(r#"C:\\Program Files\\\"tool\""#));
        assert_eq!(first, codex_config(&first, &config).unwrap().output);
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
        assert!(codex_config(input, &config)
            .unwrap()
            .output
            .starts_with(input));
    }
}
