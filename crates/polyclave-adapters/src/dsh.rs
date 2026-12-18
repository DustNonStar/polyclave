use crate::{
    apply_reviewer_build_env, apply_temp_dir_env, base_environment, dsh_user_home, effort_level,
    is_reviewer_allowed_user_mcp_server, prepare_isolated_home_from, prepare_staging_tmp_dir,
    prepare_worker_scratch_dir, push_option, roots, tmp_dsh_patch_path, Error, WorkerCommand,
    WorkerContext, WorkerIsolation,
};
use polyclave_os::{resolve_cli_binary, write_private_file};
use polyclave_proto::{AgentEvent, ReasoningEffort, Vendor};
use serde_json::Value;
use std::{
    collections::HashSet,
    ffi::OsString,
    path::{Path, PathBuf},
};

fn yaml_quote(value: &str) -> Result<String, Error> {
    if value.chars().any(char::is_control) {
        return Err(Error::Invalid);
    }
    serde_json::to_string(value).map_err(|_| Error::Invalid)
}

fn yaml_provider(provider: &str) -> Result<String, Error> {
    if provider.is_empty() || provider.chars().any(char::is_control) {
        return Err(Error::Invalid);
    }
    if provider
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    {
        Ok(provider.to_owned())
    } else {
        yaml_quote(provider)
    }
}

/// Splits a configured model string into `(provider, model_id)` on the first `/`.
/// Strings without `/` default to provider `deepseek-official`.
/// Returns `None` for unset, empty, whitespace-only, `"default"`, or malformed `a/` / `/b` inputs.
pub fn dsh_split_provider_model(model: &str) -> Option<(&str, &str)> {
    let trimmed = dsh_model_override(Some(model))?;
    match trimmed.split_once('/') {
        Some((provider, model_id)) => {
            let provider = provider.trim();
            let model_id = model_id.trim();
            if provider.is_empty() || model_id.is_empty() {
                None
            } else {
                Some((provider, model_id))
            }
        }
        None => Some(("deepseek-official", trimmed)),
    }
}

/// Returns `<user_dsh_home>/profiles/headless/cordis.patch.yml` if it exists as a file.
pub fn dsh_user_headless_patch_from(user_dsh_home: Option<&Path>) -> Option<PathBuf> {
    let candidate = user_dsh_home?
        .join("profiles")
        .join("headless")
        .join("cordis.patch.yml");
    candidate.is_file().then_some(candidate)
}

/// Returns the user's headless `cordis.patch.yml` from `DSH_HOME` or `~/.dsh`, if present.
pub fn dsh_user_headless_patch() -> Option<PathBuf> {
    dsh_user_headless_patch_from(dsh_user_home().as_deref())
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct DshModelSelection {
    provider: String,
    model: String,
    reasoning_effort: Option<String>,
}

enum DshModelPatch {
    NotTarget,
    NoConfig,
    Config(Option<DshModelSelection>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum ExistingDshSelection {
    Absent,
    Resolved(DshModelSelection),
    Unresolved,
}

fn leading_spaces(line: &str) -> usize {
    line.bytes().take_while(|byte| *byte == b' ').count()
}

fn top_level_item_content(line: &str) -> Option<&str> {
    let rest = line.strip_prefix('-')?;
    match rest.chars().next() {
        Some(ch) if ch.is_whitespace() || ch == '{' => Some(rest.trim_start()),
        _ => None,
    }
}

fn strip_yaml_comment(raw: &str) -> &str {
    let bytes = raw.as_bytes();
    let mut quote = None;
    let mut escaped = false;
    let mut index = 0;
    while index < bytes.len() {
        let byte = bytes[index];
        if let Some(open) = quote {
            if open == b'"' && escaped {
                escaped = false;
            } else if open == b'"' && byte == b'\\' {
                escaped = true;
            } else if byte == open {
                if open == b'\'' && index + 1 < bytes.len() && bytes[index + 1] == b'\'' {
                    index += 2;
                    continue;
                }
                quote = None;
            }
        } else if byte == b'"' || byte == b'\'' {
            quote = Some(byte);
        } else if byte == b'#' && (index == 0 || bytes[index - 1].is_ascii_whitespace()) {
            return &raw[..index];
        }
        index += 1;
    }
    raw
}

fn parse_yaml_scalar(raw: &str) -> Option<String> {
    let raw = strip_yaml_comment(raw).trim();
    if raw.is_empty() {
        return None;
    }
    if raw.starts_with('"') {
        let value: String = serde_json::from_str(raw).ok()?;
        return (!value.is_empty()).then_some(value);
    }
    if raw.starts_with('\'') {
        let inner = raw.strip_prefix('\'')?.strip_suffix('\'')?;
        let value = inner.replace("''", "'");
        return (!value.is_empty()).then_some(value);
    }
    if matches!(
        raw.chars().next(),
        Some('{' | '[' | '&' | '*' | '!' | '|' | '>')
    ) {
        return None;
    }
    (!raw.is_empty()).then(|| raw.to_owned())
}

fn split_flow_mapping(raw: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut start = 0;
    let mut quote = None;
    let mut escaped = false;
    for (index, ch) in raw.char_indices() {
        if let Some(open) = quote {
            if open == '"' && escaped {
                escaped = false;
            } else if open == '"' && ch == '\\' {
                escaped = true;
            } else if ch == open {
                quote = None;
            }
        } else if ch == '"' || ch == '\'' {
            quote = Some(ch);
        } else if ch == ',' {
            parts.push(&raw[start..index]);
            start = index + 1;
        }
    }
    parts.push(&raw[start..]);
    parts
}

fn fill_model_field(
    provider: &mut Option<String>,
    model: &mut Option<String>,
    reasoning_effort: &mut Option<String>,
    content: &str,
) -> bool {
    if let Some(value) = content.strip_prefix("provider:") {
        let Some(value) = parse_yaml_scalar(value) else {
            return false;
        };
        *provider = Some(value);
    } else if let Some(value) = content.strip_prefix("model:") {
        let Some(value) = parse_yaml_scalar(value) else {
            return false;
        };
        *model = Some(value);
    } else if let Some(value) = content.strip_prefix("reasoningEffort:") {
        let Some(value) = parse_yaml_scalar(value) else {
            return false;
        };
        *reasoning_effort = Some(value);
    }
    true
}

fn parse_agent_default_model_patch(block: &[&str]) -> DshModelPatch {
    let Some(first) = block.first() else {
        return DshModelPatch::NotTarget;
    };
    let Some(first_content) = top_level_item_content(first.trim_end_matches('\r')) else {
        return DshModelPatch::NotTarget;
    };
    if first_content.starts_with('{') {
        return if first_content.contains("agent-default-model") {
            DshModelPatch::Config(None)
        } else {
            DshModelPatch::NotTarget
        };
    }
    let mut id = None;
    let mut config = None;
    for (index, raw_line) in block.iter().enumerate() {
        let line = raw_line.trim_end_matches('\r');
        let (indent, content) = if index == 0 {
            (2, first_content)
        } else {
            let indent = leading_spaces(line);
            (indent, &line[indent..])
        };
        if indent != 2 || content.trim().is_empty() || content.trim_start().starts_with('#') {
            continue;
        }
        if let Some(value) = content.strip_prefix("id:") {
            id = parse_yaml_scalar(value);
        } else if let Some(value) = content.strip_prefix("config:") {
            config = Some((index, value));
        }
    }
    if id.as_deref() != Some("agent-default-model") {
        return DshModelPatch::NotTarget;
    }
    let Some((config_index, inline)) = config else {
        return DshModelPatch::NoConfig;
    };
    let inline = strip_yaml_comment(inline).trim();
    if matches!(inline, "null" | "~") {
        return DshModelPatch::Config(None);
    }

    let mut provider = None;
    let mut model = None;
    let mut reasoning_effort = None;
    let mut unresolved = false;
    if !inline.is_empty() {
        if inline == "{}" {
            return DshModelPatch::Config(None);
        }
        let Some(inner) = inline.strip_prefix('{').and_then(|v| v.strip_suffix('}')) else {
            // YAML expressions and other dynamic config values are left to the
            // user's layer; this best-effort reader only restates literal data.
            return DshModelPatch::Config(None);
        };
        for entry in split_flow_mapping(inner) {
            let Some((key, value)) = entry.split_once(':') else {
                continue;
            };
            unresolved |= !fill_model_field(
                &mut provider,
                &mut model,
                &mut reasoning_effort,
                &format!("{}:{value}", key.trim()),
            );
        }
    } else {
        for raw_line in &block[config_index + 1..] {
            let line = raw_line.trim_end_matches('\r');
            if line.trim().is_empty() || line.trim_start().starts_with('#') {
                continue;
            }
            let indent = leading_spaces(line);
            if indent <= 2 {
                break;
            }
            if indent != 4 {
                continue;
            }
            unresolved |= !fill_model_field(
                &mut provider,
                &mut model,
                &mut reasoning_effort,
                &line[indent..],
            );
        }
    }
    let selection = (!unresolved).then_some(()).and_then(|_| {
        provider
            .zip(model)
            .map(|(provider, model)| DshModelSelection {
                provider,
                model,
                reasoning_effort,
            })
    });
    DshModelPatch::Config(selection)
}

fn parse_existing_dsh_model_selection(raw: &str) -> ExistingDshSelection {
    let lines: Vec<&str> = raw.lines().collect();
    let mut current = ExistingDshSelection::Absent;
    let mut index = 0;
    while index < lines.len() {
        let line = lines[index].trim_end_matches('\r');
        if top_level_item_content(line).is_none() {
            index += 1;
            continue;
        }
        let start = index;
        index += 1;
        while index < lines.len() {
            let next = lines[index].trim_end_matches('\r');
            if top_level_item_content(next).is_some() || next == "---" || next == "..." {
                break;
            }
            index += 1;
        }
        match parse_agent_default_model_patch(&lines[start..index]) {
            DshModelPatch::NotTarget | DshModelPatch::NoConfig => {}
            DshModelPatch::Config(Some(selection)) => {
                current = ExistingDshSelection::Resolved(selection)
            }
            DshModelPatch::Config(None) => current = ExistingDshSelection::Unresolved,
        }
    }
    current
}

fn preserved_dsh_reasoning_effort(selection: &DshModelSelection) -> Result<Option<String>, Error> {
    let Some(raw) = selection.reasoning_effort.as_deref() else {
        return Ok(None);
    };
    let effort = raw.trim();
    if effort.is_empty() {
        return Err(Error::Invalid);
    }
    if is_native_deepseek_provider(&selection.provider) {
        if matches!(effort, "off" | "low" | "high" | "max") {
            return Ok(Some(effort.to_owned()));
        }
        return Err(Error::UnsupportedReasoningEffort {
            model: format!("{}/{}", selection.provider, selection.model),
            requested: effort.to_owned(),
        });
    }
    if effort.chars().any(char::is_control) {
        return Err(Error::Invalid);
    }
    Ok(Some(effort.to_owned()))
}

fn is_native_deepseek_provider(provider: &str) -> bool {
    matches!(provider, "deepseek-official" | "deepseek-account")
}

fn dsh_effort_level(
    provider: &str,
    model: &str,
    effort: ReasoningEffort,
) -> Result<&'static str, Error> {
    let level = effort_level(effort);
    if is_native_deepseek_provider(provider) {
        match effort {
            ReasoningEffort::Low | ReasoningEffort::High | ReasoningEffort::Max => Ok(level),
            ReasoningEffort::Medium | ReasoningEffort::Xhigh => {
                Err(Error::UnsupportedReasoningEffort {
                    model: format!("{provider}/{model}"),
                    requested: level.to_owned(),
                })
            }
        }
    } else {
        Ok(level)
    }
}

fn yaml_effort(value: &str) -> Result<String, Error> {
    if !value.is_empty()
        && value
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.'))
    {
        Ok(value.to_owned())
    } else {
        yaml_quote(value)
    }
}

fn yaml_entry_id(id: &str) -> Result<String, Error> {
    if id.is_empty() || id.chars().any(char::is_control) {
        return Err(Error::DshProfileUnparsable);
    }
    let reserved = matches!(
        id.to_ascii_lowercase().as_str(),
        "true" | "false" | "null" | "~"
    );
    let starts_safe = id
        .chars()
        .next()
        .is_some_and(|ch| ch.is_ascii_alphabetic() || ch == '_');
    if !reserved
        && starts_safe
        && id
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.'))
    {
        Ok(id.to_owned())
    } else {
        yaml_quote(id)
    }
}

const DSH_MCP_CLIENT_PLUGIN: &str = "@deepseek-ai/dsh-mcp-client";
const DSH_MCP_MANAGER_PLUGIN: &str = "@deepseek-ai/dsh-mcp-manager";
const DSH_MCP_MANAGER_SERVER_PLUGIN: &str = "@deepseek-ai/dsh-mcp-manager/server";

fn is_dsh_group_plugin(name: &str) -> bool {
    matches!(
        name,
        "cordis:group" | "@deepseek-ai/cordis-plugin-group" | "cordis-plugin-group"
    )
}

fn is_dsh_include_plugin(name: &str) -> bool {
    matches!(
        name,
        "cordis:include" | "@deepseek-ai/cordis-plugin-include" | "cordis-plugin-include"
    )
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum YamlValue {
    Null,
    Scalar(String),
    JsExpr,
    Seq(Vec<YamlValue>),
    Map(Vec<(String, YamlValue)>),
}

fn is_seq_item(content: &str) -> bool {
    content == "-" || content.starts_with("- ") || content.starts_with("-\t")
}

fn is_block_scalar_header(raw: &str) -> bool {
    let trimmed = strip_yaml_comment(raw).trim();
    let Some(rest) = trimmed
        .strip_prefix('|')
        .or_else(|| trimmed.strip_prefix('>'))
    else {
        return false;
    };
    let mut saw_chomp = false;
    let mut saw_indent = false;
    for ch in rest.chars() {
        match ch {
            '-' | '+' if !saw_chomp => saw_chomp = true,
            '1'..='9' if !saw_indent => saw_indent = true,
            _ => return false,
        }
    }
    true
}

fn parse_single_quoted_scalar(raw: &str) -> Result<String, Error> {
    let Some(rest) = raw.strip_prefix('\'') else {
        return Err(Error::DshProfileUnparsable);
    };
    let mut out = String::new();
    let mut chars = rest.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\'' {
            if chars.peek() == Some(&'\'') {
                chars.next();
                out.push('\'');
            } else if chars.next().is_none() {
                return Ok(out);
            } else {
                return Err(Error::DshProfileUnparsable);
            }
        } else {
            out.push(ch);
        }
    }
    Err(Error::DshProfileUnparsable)
}

fn parse_inline_scalar(raw: &str) -> Result<YamlValue, Error> {
    let raw = strip_yaml_comment(raw).trim();
    if raw.is_empty() {
        return Ok(YamlValue::Null);
    }
    if raw.starts_with('"') {
        return serde_json::from_str::<String>(raw)
            .map(YamlValue::Scalar)
            .map_err(|_| Error::DshProfileUnparsable);
    }
    if raw.starts_with('\'') {
        return parse_single_quoted_scalar(raw).map(YamlValue::Scalar);
    }
    if let Some(rest) = raw.strip_prefix("!!js") {
        if rest.is_empty() || rest.starts_with(|c: char| c.is_ascii_whitespace()) {
            return Ok(YamlValue::JsExpr);
        }
        return Err(Error::DshProfileUnparsable);
    }
    if matches!(
        raw.chars().next(),
        Some('&' | '*' | '!' | '[' | '{' | ']' | '}' | ',' | '@' | '`')
    ) || raw == "?"
        || raw.starts_with("? ")
        || raw.starts_with("?\t")
        || raw == ":"
        || raw.starts_with(": ")
        || raw.starts_with(":\t")
    {
        return Err(Error::DshProfileUnparsable);
    }
    if matches!(raw, "null" | "Null" | "NULL" | "~") {
        return Ok(YamlValue::Null);
    }
    Ok(YamlValue::Scalar(raw.to_owned()))
}

fn split_mapping_key_value(line: &str) -> Result<Option<(String, &str)>, Error> {
    if line.starts_with('"') {
        let bytes = line.as_bytes();
        let mut i = 1;
        let mut escaped = false;
        let mut end = None;
        while i < bytes.len() {
            if escaped {
                escaped = false;
            } else if bytes[i] == b'\\' {
                escaped = true;
            } else if bytes[i] == b'"' {
                end = Some(i);
                break;
            }
            i += 1;
        }
        let Some(end) = end else {
            return Err(Error::DshProfileUnparsable);
        };
        let key: String =
            serde_json::from_str(&line[..=end]).map_err(|_| Error::DshProfileUnparsable)?;
        let after = line[end + 1..].trim_start_matches(' ');
        if let Some(rest) = after.strip_prefix(':') {
            if rest.is_empty() || rest.starts_with(' ') || rest.starts_with('\t') {
                return Ok(Some((key, rest)));
            }
        }
        return Ok(None);
    }
    if line.starts_with('\'') {
        let bytes = line.as_bytes();
        let mut i = 1;
        let mut end = None;
        while i < bytes.len() {
            if bytes[i] == b'\'' {
                if i + 1 < bytes.len() && bytes[i + 1] == b'\'' {
                    i += 2;
                    continue;
                }
                end = Some(i);
                break;
            }
            i += 1;
        }
        let Some(end) = end else {
            return Err(Error::DshProfileUnparsable);
        };
        let key = parse_single_quoted_scalar(&line[..=end])?;
        let after = line[end + 1..].trim_start_matches(' ');
        if let Some(rest) = after.strip_prefix(':') {
            if rest.is_empty() || rest.starts_with(' ') || rest.starts_with('\t') {
                return Ok(Some((key, rest)));
            }
        }
        return Ok(None);
    }
    if matches!(
        line.chars().next(),
        Some('&' | '*' | '!' | '[' | '{' | ']' | '}' | ',' | '#' | '?' | '@')
    ) {
        return Ok(None);
    }
    let bytes = line.as_bytes();
    for (i, &b) in bytes.iter().enumerate() {
        if b == b'#' && (i == 0 || bytes[i - 1].is_ascii_whitespace()) {
            break;
        }
        if b == b':' {
            let next = bytes.get(i + 1).copied();
            if next.is_none() || matches!(next, Some(b' ' | b'\t')) {
                let key = line[..i].trim_end();
                if key.is_empty() {
                    return Err(Error::DshProfileUnparsable);
                }
                return Ok(Some((key.to_owned(), &line[i + 1..])));
            }
        }
    }
    Ok(None)
}

struct FlowParser<'a> {
    src: &'a str,
    pos: usize,
}

impl<'a> FlowParser<'a> {
    fn new(src: &'a str) -> Self {
        Self { src, pos: 0 }
    }

    fn skip_ws(&mut self) {
        let bytes = self.src.as_bytes();
        while self.pos < bytes.len() && matches!(bytes[self.pos], b' ' | b'\t' | b'\n' | b'\r') {
            self.pos += 1;
        }
    }

    fn peek(&self) -> Option<u8> {
        self.src.as_bytes().get(self.pos).copied()
    }

    fn parse_double_quoted(&mut self) -> Result<String, Error> {
        let start = self.pos;
        let bytes = self.src.as_bytes();
        self.pos += 1;
        let mut escaped = false;
        while self.pos < bytes.len() {
            let b = bytes[self.pos];
            self.pos += 1;
            if escaped {
                escaped = false;
            } else if b == b'\\' {
                escaped = true;
            } else if b == b'"' {
                return serde_json::from_str::<String>(&self.src[start..self.pos])
                    .map_err(|_| Error::DshProfileUnparsable);
            }
        }
        Err(Error::DshProfileUnparsable)
    }

    fn parse_single_quoted(&mut self) -> Result<String, Error> {
        let start = self.pos;
        let bytes = self.src.as_bytes();
        self.pos += 1;
        while self.pos < bytes.len() {
            if bytes[self.pos] == b'\'' {
                if self.pos + 1 < bytes.len() && bytes[self.pos + 1] == b'\'' {
                    self.pos += 2;
                    continue;
                }
                self.pos += 1;
                return parse_single_quoted_scalar(&self.src[start..self.pos]);
            }
            self.pos += 1;
        }
        Err(Error::DshProfileUnparsable)
    }

    fn parse_plain_scalar(&mut self, is_key: bool) -> Result<YamlValue, Error> {
        let start = self.pos;
        let bytes = self.src.as_bytes();
        while self.pos < bytes.len() {
            let b = bytes[self.pos];
            if matches!(b, b',' | b']' | b'}') {
                break;
            }
            if is_key && b == b':' {
                break;
            }
            self.pos += 1;
        }
        let raw = self.src[start..self.pos].trim_end();
        if raw.is_empty() {
            return Err(Error::DshProfileUnparsable);
        }
        if matches!(raw, "null" | "Null" | "NULL" | "~") {
            Ok(YamlValue::Null)
        } else {
            Ok(YamlValue::Scalar(raw.to_owned()))
        }
    }

    fn parse_value(&mut self) -> Result<YamlValue, Error> {
        self.skip_ws();
        match self.peek() {
            Some(b'[') => self.parse_seq(),
            Some(b'{') => self.parse_map(),
            Some(b'"') => self.parse_double_quoted().map(YamlValue::Scalar),
            Some(b'\'') => self.parse_single_quoted().map(YamlValue::Scalar),
            Some(b'!') => {
                if let Some(rest) = self.src[self.pos..].strip_prefix("!!js") {
                    if rest.is_empty()
                        || rest.starts_with(|c: char| {
                            c.is_ascii_whitespace() || matches!(c, ',' | ']' | '}')
                        })
                    {
                        self.pos += 4;
                        self.skip_ws();
                        if !matches!(self.peek(), None | Some(b',' | b']' | b'}')) {
                            let _ = self.parse_value()?;
                        }
                        return Ok(YamlValue::JsExpr);
                    }
                }
                Err(Error::DshProfileUnparsable)
            }
            Some(b'&' | b'*' | b']' | b'}' | b',' | b'?' | b':' | b'@' | b'`') | None => {
                Err(Error::DshProfileUnparsable)
            }
            Some(_) => self.parse_plain_scalar(false),
        }
    }

    fn parse_seq(&mut self) -> Result<YamlValue, Error> {
        self.pos += 1;
        let mut items = Vec::new();
        loop {
            self.skip_ws();
            if self.peek() == Some(b']') {
                self.pos += 1;
                return Ok(YamlValue::Seq(items));
            }
            items.push(self.parse_value()?);
            self.skip_ws();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b']') => {
                    self.pos += 1;
                    return Ok(YamlValue::Seq(items));
                }
                _ => return Err(Error::DshProfileUnparsable),
            }
        }
    }

    fn parse_map(&mut self) -> Result<YamlValue, Error> {
        self.pos += 1;
        let mut entries = Vec::new();
        loop {
            self.skip_ws();
            if self.peek() == Some(b'}') {
                self.pos += 1;
                return Ok(YamlValue::Map(entries));
            }
            let key = match self.peek() {
                Some(b'"') => self.parse_double_quoted()?,
                Some(b'\'') => self.parse_single_quoted()?,
                Some(
                    b'&' | b'*' | b'!' | b'[' | b'{' | b']' | b'}' | b',' | b'?' | b':' | b'@'
                    | b'`',
                )
                | None => {
                    return Err(Error::DshProfileUnparsable);
                }
                Some(_) => match self.parse_plain_scalar(true)? {
                    YamlValue::Scalar(key) if !key.is_empty() => key,
                    _ => return Err(Error::DshProfileUnparsable),
                },
            };
            if key == "<<" {
                return Err(Error::DshProfileUnparsable);
            }
            self.skip_ws();
            if self.peek() != Some(b':') {
                return Err(Error::DshProfileUnparsable);
            }
            self.pos += 1;
            self.skip_ws();
            let val = if matches!(self.peek(), Some(b',' | b'}')) {
                YamlValue::Null
            } else {
                self.parse_value()?
            };
            entries.push((key, val));
            self.skip_ws();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b'}') => {
                    self.pos += 1;
                    return Ok(YamlValue::Map(entries));
                }
                _ => return Err(Error::DshProfileUnparsable),
            }
        }
    }
}

struct YamlParser<'a> {
    lines: Vec<&'a str>,
    pos: usize,
}

impl<'a> YamlParser<'a> {
    fn new(raw: &'a str) -> Self {
        let raw = raw.strip_prefix('\u{feff}').unwrap_or(raw);
        let lines = raw.lines().map(|l| l.trim_end_matches('\r')).collect();
        Self { lines, pos: 0 }
    }

    fn skip_blank_and_comments(&mut self) -> Result<(), Error> {
        while self.pos < self.lines.len() {
            let line = self.lines[self.pos];
            let trimmed = line.trim_start();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                self.pos += 1;
                continue;
            }
            let spaces = leading_spaces(line);
            if line.as_bytes().get(spaces) == Some(&b'\t') {
                return Err(Error::DshProfileUnparsable);
            }
            break;
        }
        Ok(())
    }

    fn peek_indent(&self) -> Result<Option<(usize, &'a str)>, Error> {
        let Some(&line) = self.lines.get(self.pos) else {
            return Ok(None);
        };
        let spaces = leading_spaces(line);
        if line.as_bytes().get(spaces) == Some(&b'\t') {
            return Err(Error::DshProfileUnparsable);
        }
        Ok(Some((spaces, &line[spaces..])))
    }

    fn parse_document(&mut self) -> Result<YamlValue, Error> {
        self.skip_blank_and_comments()?;
        if self.pos >= self.lines.len() {
            return Ok(YamlValue::Null);
        }
        if let Some((0, content)) = self.peek_indent()? {
            if content == "---" || content.starts_with("--- ") || content.starts_with("---#") {
                self.pos += 1;
                self.skip_blank_and_comments()?;
                if self.pos >= self.lines.len() {
                    return Ok(YamlValue::Null);
                }
                if let Some((0, end_content)) = self.peek_indent()? {
                    if end_content == "..." {
                        self.pos += 1;
                        self.skip_blank_and_comments()?;
                        if self.pos < self.lines.len() {
                            return Err(Error::DshProfileUnparsable);
                        }
                        return Ok(YamlValue::Null);
                    }
                }
            }
        }
        let value = self.parse_block_value(0)?;
        self.skip_blank_and_comments()?;
        if let Some((0, content)) = self.peek_indent()? {
            if content == "..." {
                self.pos += 1;
                self.skip_blank_and_comments()?;
            }
        }
        if self.pos < self.lines.len() {
            return Err(Error::DshProfileUnparsable);
        }
        Ok(value)
    }

    fn parse_block_value(&mut self, min_indent: usize) -> Result<YamlValue, Error> {
        self.skip_blank_and_comments()?;
        let Some((indent, content)) = self.peek_indent()? else {
            return Ok(YamlValue::Null);
        };
        if indent < min_indent || content == "---" || content == "..." {
            return Ok(YamlValue::Null);
        }
        if is_seq_item(content) {
            self.parse_block_seq(indent)
        } else if content.starts_with('[') || content.starts_with('{') {
            self.pos += 1;
            self.parse_flow_starting_with(content)
        } else if split_mapping_key_value(content)?.is_some() {
            self.parse_block_map(indent)
        } else {
            self.pos += 1;
            self.parse_inline_or_block_scalar(content, indent)
        }
    }

    fn parse_block_seq(&mut self, seq_indent: usize) -> Result<YamlValue, Error> {
        let mut items = Vec::new();
        loop {
            self.skip_blank_and_comments()?;
            let Some((indent, content)) = self.peek_indent()? else {
                break;
            };
            if indent < seq_indent || content == "---" || content == "..." {
                break;
            }
            if indent > seq_indent {
                return Err(Error::DshProfileUnparsable);
            }
            if !is_seq_item(content) {
                break;
            }
            self.pos += 1;
            let rest = content
                .strip_prefix('-')
                .ok_or(Error::DshProfileUnparsable)?;
            if rest.starts_with('\t') {
                return Err(Error::DshProfileUnparsable);
            }
            let extra_spaces = leading_spaces(rest);
            let after_dash = &rest[extra_spaces..];
            let item_indent = seq_indent + 1 + extra_spaces;
            if after_dash.is_empty() || after_dash.starts_with('#') {
                self.skip_blank_and_comments()?;
                if let Some((next_indent, next_content)) = self.peek_indent()? {
                    if next_indent > seq_indent && next_content != "---" && next_content != "..." {
                        items.push(self.parse_block_value(next_indent)?);
                        continue;
                    }
                }
                items.push(YamlValue::Null);
            } else if after_dash.starts_with('[') || after_dash.starts_with('{') {
                items.push(self.parse_flow_starting_with(after_dash)?);
            } else if let Some((key, val_rest)) = split_mapping_key_value(after_dash)? {
                if key == "<<" {
                    return Err(Error::DshProfileUnparsable);
                }
                let first_val = self.parse_mapping_value(val_rest, item_indent)?;
                let entries = self.parse_block_map_entries(item_indent, vec![(key, first_val)])?;
                items.push(YamlValue::Map(entries));
            } else {
                items.push(self.parse_inline_or_block_scalar(after_dash, seq_indent)?);
            }
        }
        Ok(YamlValue::Seq(items))
    }

    fn parse_block_map(&mut self, map_indent: usize) -> Result<YamlValue, Error> {
        let entries = self.parse_block_map_entries(map_indent, Vec::new())?;
        Ok(YamlValue::Map(entries))
    }

    fn parse_block_map_entries(
        &mut self,
        map_indent: usize,
        mut entries: Vec<(String, YamlValue)>,
    ) -> Result<Vec<(String, YamlValue)>, Error> {
        loop {
            self.skip_blank_and_comments()?;
            let Some((indent, content)) = self.peek_indent()? else {
                break;
            };
            if indent < map_indent || content == "---" || content == "..." {
                break;
            }
            if indent > map_indent {
                return Err(Error::DshProfileUnparsable);
            }
            if is_seq_item(content) {
                break;
            }
            let Some((key, val_rest)) = split_mapping_key_value(content)? else {
                return Err(Error::DshProfileUnparsable);
            };
            if key == "<<" {
                return Err(Error::DshProfileUnparsable);
            }
            self.pos += 1;
            let val = self.parse_mapping_value(val_rest, map_indent)?;
            entries.push((key, val));
        }
        Ok(entries)
    }

    fn parse_mapping_value(
        &mut self,
        val_rest: &'a str,
        key_indent: usize,
    ) -> Result<YamlValue, Error> {
        let trimmed = val_rest.trim_start();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            self.skip_blank_and_comments()?;
            if let Some((next_indent, next_content)) = self.peek_indent()? {
                if next_content != "---" && next_content != "..." {
                    if next_indent > key_indent {
                        return self.parse_block_value(next_indent);
                    }
                    if next_indent == key_indent && is_seq_item(next_content) {
                        return self.parse_block_seq(next_indent);
                    }
                }
            }
            return Ok(YamlValue::Null);
        }
        if trimmed.starts_with('[') || trimmed.starts_with('{') {
            return self.parse_flow_starting_with(trimmed);
        }
        self.parse_inline_or_block_scalar(trimmed, key_indent)
    }

    fn parse_inline_or_block_scalar(
        &mut self,
        trimmed: &'a str,
        parent_indent: usize,
    ) -> Result<YamlValue, Error> {
        if let Some(rest) = trimmed.strip_prefix("!!js") {
            if !rest.is_empty() && !rest.starts_with(|c: char| c.is_ascii_whitespace()) {
                return Err(Error::DshProfileUnparsable);
            }
            let expr_part = rest.trim_start();
            if is_block_scalar_header(expr_part) {
                let _ = self.consume_block_scalar(parent_indent);
            }
            return Ok(YamlValue::JsExpr);
        }
        if is_block_scalar_header(trimmed) {
            let text = self.consume_block_scalar(parent_indent);
            return Ok(YamlValue::Scalar(text));
        }
        parse_inline_scalar(trimmed)
    }

    fn consume_block_scalar(&mut self, parent_indent: usize) -> String {
        let mut out = Vec::new();
        let mut block_indent: Option<usize> = None;
        while self.pos < self.lines.len() {
            let line = self.lines[self.pos];
            if line.trim().is_empty() {
                out.push("");
                self.pos += 1;
                continue;
            }
            let indent = leading_spaces(line);
            if indent <= parent_indent {
                break;
            }
            let strip = *block_indent.get_or_insert(indent);
            let cut = strip.min(indent);
            out.push(&line[cut..]);
            self.pos += 1;
        }
        out.join("\n")
    }

    fn parse_flow_starting_with(&mut self, first_part: &'a str) -> Result<YamlValue, Error> {
        let mut buf = String::new();
        let mut depth: usize = 0;
        let mut quote: Option<u8> = None;
        let mut escaped = false;
        let mut chunk = first_part;
        loop {
            let bytes = chunk.as_bytes();
            let mut end = bytes.len();
            let mut i = 0;
            while i < bytes.len() {
                let b = bytes[i];
                if let Some(open) = quote {
                    if open == b'"' && escaped {
                        escaped = false;
                    } else if open == b'"' && b == b'\\' {
                        escaped = true;
                    } else if b == open {
                        if open == b'\'' && i + 1 < bytes.len() && bytes[i + 1] == b'\'' {
                            i += 2;
                            continue;
                        }
                        quote = None;
                    }
                } else if b == b'"' || b == b'\'' {
                    quote = Some(b);
                } else if b == b'#' && (i == 0 || bytes[i - 1].is_ascii_whitespace()) {
                    end = i;
                    break;
                } else if b == b'[' || b == b'{' {
                    depth += 1;
                } else if b == b']' || b == b'}' {
                    if depth == 0 {
                        return Err(Error::DshProfileUnparsable);
                    }
                    depth -= 1;
                }
                i += 1;
            }
            if !buf.is_empty() {
                buf.push(' ');
            }
            buf.push_str(&chunk[..end]);
            if depth == 0 && quote.is_none() {
                break;
            }
            if self.pos >= self.lines.len() {
                return Err(Error::DshProfileUnparsable);
            }
            chunk = self.lines[self.pos];
            self.pos += 1;
        }
        let mut flow = FlowParser::new(&buf);
        let value = flow.parse_value()?;
        flow.skip_ws();
        if flow.pos != flow.src.len() {
            return Err(Error::DshProfileUnparsable);
        }
        Ok(value)
    }
}

#[derive(Clone, Copy)]
enum MountContext<'a> {
    /// Entries at this level are registered in `patch.ts`'s `entries` map by
    /// their own `id` (top-level patches, `insert:` items, and children of a
    /// `group: true` entry whose parent is also directly mounted).
    Direct,
    /// Entries at this level are not guaranteed to be registered in
    /// `patch.ts`'s `entries` map (for example children of `cordis:group` /
    /// `cordis-plugin-group` without `group: true`, or a top-level `config:`
    /// sequence replacement). Disabling any MCP entry inside this subtree must
    /// disable `enclosing_id` (the nearest directly-mounted ancestor's `id`),
    /// or fail closed if no such `id` exists.
    Unmounted { enclosing_id: Option<&'a str> },
}

#[derive(Default)]
struct DshMcpCollector {
    disable_ids: Vec<String>,
    allowed_mcp_ids: HashSet<String>,
    mcp_manager_ids: HashSet<String>,
}

impl DshMcpCollector {
    fn push_disable_id(&mut self, id: String) {
        if !self.disable_ids.iter().any(|existing| existing == &id) {
            self.disable_ids.push(id);
        }
    }
}

fn lookup_map_field<'a>(fields: &'a [(String, YamlValue)], target: &str) -> Option<&'a YamlValue> {
    fields
        .iter()
        .rev()
        .find(|(k, _)| k == target)
        .map(|(_, v)| v)
}

fn extract_literal_entry_id(fields: &[(String, YamlValue)]) -> Result<Option<&str>, Error> {
    match lookup_map_field(fields, "id") {
        None | Some(YamlValue::Null) => Ok(None),
        Some(YamlValue::Scalar(id)) => {
            // Preserve exact quoted whitespace: `dsh` stores the raw string id
            // without trimming, so trimming here would emit a no-op disable row.
            if id.is_empty() || id.chars().any(char::is_control) {
                return Err(Error::DshProfileUnparsable);
            }
            Ok(Some(id.as_str()))
        }
        Some(_) => Err(Error::DshProfileUnparsable),
    }
}

fn resolve_disable_target(
    mount_ctx: MountContext<'_>,
    own_id: Option<&str>,
) -> Result<String, Error> {
    let target = match mount_ctx {
        MountContext::Direct => own_id,
        MountContext::Unmounted { enclosing_id } => enclosing_id,
    };
    target.map(str::to_owned).ok_or(Error::DshProfileUnparsable)
}

fn mcp_client_config_is_allowlisted(config: Option<&YamlValue>) -> bool {
    let Some(YamlValue::Map(cfg_fields)) = config else {
        return false;
    };
    matches!(
        lookup_map_field(cfg_fields, "serverName"),
        Some(YamlValue::Scalar(server_name)) if is_reviewer_allowed_user_mcp_server(server_name)
    )
}

/// Checks whether a `@deepseek-ai/dsh-mcp-manager` `config` mounts any
/// non-allowlisted server. Returns `Ok(true)` if the manager row must be
/// disabled, `Ok(false)` if it only configures allowlisted (or zero) servers,
/// and `Err(DshProfileUnparsable)` if `config` or `config.servers` is dynamic
/// or malformed.
fn mcp_manager_config_needs_disable(config: Option<&YamlValue>) -> Result<bool, Error> {
    let Some(cfg) = config else {
        return Ok(false);
    };
    match cfg {
        YamlValue::Null => Ok(false),
        YamlValue::Map(cfg_fields) => match lookup_map_field(cfg_fields, "servers") {
            None | Some(YamlValue::Null) => Ok(false),
            Some(YamlValue::Map(servers)) => Ok(servers.iter().any(|(server_name, value)| {
                !is_reviewer_allowed_user_mcp_server(server_name)
                    || matches!(value, YamlValue::JsExpr)
            })),
            Some(_) => Err(Error::DshProfileUnparsable),
        },
        _ => Err(Error::DshProfileUnparsable),
    }
}

fn collect_dsh_mcp_client_ids_from_items(
    items: &[YamlValue],
    mount_ctx: MountContext<'_>,
    state: &mut DshMcpCollector,
) -> Result<(), Error> {
    for item in items {
        let YamlValue::Map(fields) = item else {
            return Err(Error::DshProfileUnparsable);
        };
        let own_id = extract_literal_entry_id(fields)?;
        let name = match lookup_map_field(fields, "name") {
            None | Some(YamlValue::Null) => None,
            Some(YamlValue::Scalar(name)) => Some(name.as_str()),
            Some(_) => return Err(Error::DshProfileUnparsable),
        };
        let config = lookup_map_field(fields, "config");

        if let Some(plugin_name) = name {
            if is_dsh_include_plugin(plugin_name) {
                // `cordis:include` can load external entry files or nested
                // `initial`/`patches` lists that mount MCP clients outside our
                // patch overlay's visibility; fail closed.
                return Err(Error::DshProfileUnparsable);
            }
            if plugin_name == DSH_MCP_CLIENT_PLUGIN || plugin_name == DSH_MCP_MANAGER_SERVER_PLUGIN
            {
                if mcp_client_config_is_allowlisted(config) {
                    if matches!(mount_ctx, MountContext::Direct) {
                        if let Some(id) = own_id {
                            state.allowed_mcp_ids.insert(id.to_owned());
                        }
                    }
                } else {
                    let target = resolve_disable_target(mount_ctx, own_id)?;
                    state.push_disable_id(target);
                }
            } else if plugin_name == DSH_MCP_MANAGER_PLUGIN {
                if mcp_manager_config_needs_disable(config)? {
                    let target = resolve_disable_target(mount_ctx, own_id)?;
                    state.push_disable_id(target);
                } else if matches!(mount_ctx, MountContext::Direct) {
                    if let Some(id) = own_id {
                        state.mcp_manager_ids.insert(id.to_owned());
                    }
                }
            }
        } else if matches!(mount_ctx, MountContext::Direct) {
            if let Some(id) = own_id {
                if config.is_some() {
                    if state.allowed_mcp_ids.contains(id)
                        && !mcp_client_config_is_allowlisted(config)
                    {
                        state.push_disable_id(id.to_owned());
                    }
                    if state.mcp_manager_ids.contains(id)
                        && mcp_manager_config_needs_disable(config)?
                    {
                        state.push_disable_id(id.to_owned());
                    }
                }
            }
        }

        match lookup_map_field(fields, "insert") {
            None | Some(YamlValue::Null) => {}
            Some(YamlValue::Seq(inserted)) => {
                collect_dsh_mcp_client_ids_from_items(inserted, mount_ctx, state)?;
            }
            Some(_) => return Err(Error::DshProfileUnparsable),
        }

        let has_group_flag = match lookup_map_field(fields, "group") {
            None | Some(YamlValue::Null) => false,
            Some(YamlValue::Scalar(flag)) => flag.eq_ignore_ascii_case("true"),
            Some(_) => return Err(Error::DshProfileUnparsable),
        };
        let is_group_by_name = name.is_some_and(is_dsh_group_plugin);

        if has_group_flag {
            match config {
                None | Some(YamlValue::Null) => {}
                Some(YamlValue::Seq(children)) => {
                    collect_dsh_mcp_client_ids_from_items(children, mount_ctx, state)?;
                }
                Some(YamlValue::JsExpr) => return Err(Error::DshProfileUnparsable),
                Some(_) => {}
            }
        } else if is_group_by_name {
            // `patch.ts:119` only descends into `options.config` when
            // `options.group` is truthy. Children of a `cordis:group` /
            // `cordis-plugin-group` row without `group: true` are not mounted
            // in `entries`, so disabling a child id alone is a no-op; disable
            // the group's own mounted id instead.
            match config {
                None | Some(YamlValue::Null) => {}
                Some(YamlValue::Seq(children)) => {
                    let child_ctx = match mount_ctx {
                        MountContext::Direct => MountContext::Unmounted {
                            enclosing_id: own_id,
                        },
                        MountContext::Unmounted { enclosing_id } => {
                            MountContext::Unmounted { enclosing_id }
                        }
                    };
                    collect_dsh_mcp_client_ids_from_items(children, child_ctx, state)?;
                }
                Some(YamlValue::JsExpr) => return Err(Error::DshProfileUnparsable),
                Some(_) => {}
            }
        } else if name.is_none() {
            // A top-level patch `- id: g\n  config: [...]` may replace a base
            // group's config (`patch.ts:173-178`). Since the patch does not say
            // whether `g` has `group: true` or `name: cordis:group` in the base
            // profile, recurse with `Unmounted { enclosing_id: own_id }` so any
            // disallowed MCP child disables `g` itself.
            if let Some(YamlValue::Seq(children)) = config {
                if children
                    .iter()
                    .any(|child| matches!(child, YamlValue::Map(_) | YamlValue::JsExpr))
                {
                    let child_ctx = match mount_ctx {
                        MountContext::Direct => MountContext::Unmounted {
                            enclosing_id: own_id,
                        },
                        MountContext::Unmounted { enclosing_id } => {
                            MountContext::Unmounted { enclosing_id }
                        }
                    };
                    collect_dsh_mcp_client_ids_from_items(children, child_ctx, state)?;
                }
            }
        }
    }
    Ok(())
}

/// Parses a `cordis.patch.yml` document and returns the `id` of every entry
/// that must be disabled for `review_only` Runs:
/// - `@deepseek-ai/dsh-mcp-client` and `@deepseek-ai/dsh-mcp-manager/server`
///   entries whose `config.serverName` is not in
///   [`crate::REVIEWER_ALLOWED_USER_MCP_SERVERS`] (currently `["hindsight"]`),
/// - `@deepseek-ai/dsh-mcp-manager` entries whose `config.servers` configures
///   any non-allowlisted server,
/// - enclosing group `id`s when disallowed MCP entries live inside a
///   `cordis:group` / `cordis-plugin-group` without `group: true` or inside a
///   top-level `config:` sequence replacement.
///
/// Fails closed (`Error::DshProfileUnparsable`) on unparsable YAML, unresolved
/// aliases/merges, flow explicit keys (`?`), dynamic `name`/`group`,
/// `cordis:include` entries, or any disallowed MCP entry lacking a mounted
/// literal `id`.
fn collect_dsh_mcp_client_ids(raw: &str) -> Result<Vec<String>, Error> {
    let mut parser = YamlParser::new(raw);
    let doc = parser.parse_document()?;
    let mut state = DshMcpCollector::default();
    match doc {
        YamlValue::Null => Ok(state.disable_ids),
        YamlValue::Seq(items) => {
            collect_dsh_mcp_client_ids_from_items(&items, MountContext::Direct, &mut state)?;
            Ok(state.disable_ids)
        }
        _ => Err(Error::DshProfileUnparsable),
    }
}

/// Renders a `--patch` YAML overlay for `dsh --profile headless`.
///
/// Always re-enables the `credentials` plugin (which `headless` disables) so
/// `dsh` authenticates with the linked `.credentials.yaml` in `DSH_HOME`.
/// Optionally pins `agent-default-model` (split into `provider` + `model`) and
/// injects `mcp-polyclave` (`@deepseek-ai/dsh-mcp-client`) over `streamable-http`.
pub fn render_dsh_patch_yaml(
    mcp: Option<(&str, &str)>,
    model: Option<&str>,
) -> Result<String, Error> {
    render_dsh_patch_yaml_for_profile(mcp, model, None, None)
}

/// Renders the overlay while carrying an explicit Polyclave reasoning effort.
///
/// DeepSeek's installed adapter accepts `off`, `low`, `high`, and `max`; the
/// Polyclave request enum exposes `low`, `high`, and `max` without downgrading
/// `medium` or `xhigh`. Unspecified effort leaves the field out so the native
/// default remains in force.
pub fn render_dsh_patch_yaml_with_effort(
    mcp: Option<(&str, &str)>,
    model: Option<&str>,
    reasoning_effort: Option<ReasoningEffort>,
) -> Result<String, Error> {
    render_dsh_patch_yaml_for_profile(mcp, model, reasoning_effort, None)
}

/// Profile-aware overlay renderer. DSH replaces a patched row's `config`
/// wholesale, so when a requested model is restated the renderer copies a
/// literal reasoning effort from the user's earlier headless patch only when
/// it belongs to the same provider. An unsupported stored DeepSeek level or an
/// unresolved dynamic config fails closed instead of being dropped. Other rows
/// (provider catalogs, MCP services, plugins) stay untouched in the user's
/// file and earlier layer.
pub fn render_dsh_patch_yaml_for_profile(
    mcp: Option<(&str, &str)>,
    model: Option<&str>,
    reasoning_effort: Option<ReasoningEffort>,
    user_patch: Option<&Path>,
) -> Result<String, Error> {
    render_dsh_patch_yaml_internal(mcp, model, reasoning_effort, user_patch, false)
}

fn render_dsh_patch_yaml_internal(
    mcp: Option<(&str, &str)>,
    model: Option<&str>,
    reasoning_effort: Option<ReasoningEffort>,
    user_patch: Option<&Path>,
    review_only: bool,
) -> Result<String, Error> {
    let mut out = String::from("- id: credentials\n  disabled: false\n");
    let user_patch_raw = match user_patch {
        None => None,
        Some(path) => match std::fs::read_to_string(path) {
            Ok(raw) => Some(raw),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
            Err(_) => return Err(Error::DshProfileUnreadable),
        },
    };
    let existing = match user_patch_raw.as_deref() {
        None => ExistingDshSelection::Absent,
        Some(raw) => parse_existing_dsh_model_selection(raw),
    };
    let user_mcp_ids = if review_only {
        match user_patch_raw.as_deref() {
            None => Vec::new(),
            Some(raw) => collect_dsh_mcp_client_ids(raw)?,
        }
    } else {
        Vec::new()
    };
    let requested = if let Some(model) = model {
        let Some((provider, model_id)) = dsh_split_provider_model(model) else {
            return Err(Error::Invalid);
        };
        Some((provider.to_owned(), model_id.to_owned()))
    } else if reasoning_effort.is_some() {
        match &existing {
            ExistingDshSelection::Resolved(selection) => {
                Some((selection.provider.clone(), selection.model.clone()))
            }
            ExistingDshSelection::Absent => {
                Some(("deepseek-official".to_owned(), "deepseek-flash".to_owned()))
            }
            ExistingDshSelection::Unresolved => return Err(Error::DshModelConfigUnresolved),
        }
    } else {
        None
    };
    if let Some((provider, model_id)) = requested {
        let effort = match reasoning_effort {
            Some(effort) => Some(dsh_effort_level(&provider, &model_id, effort)?.to_owned()),
            None => match &existing {
                ExistingDshSelection::Unresolved => return Err(Error::DshModelConfigUnresolved),
                ExistingDshSelection::Resolved(selection) if selection.provider == provider => {
                    preserved_dsh_reasoning_effort(selection)?
                }
                ExistingDshSelection::Absent | ExistingDshSelection::Resolved(_) => None,
            },
        };
        let rendered_provider = yaml_provider(&provider)?;
        let quoted_model = yaml_quote(&model_id)?;
        out.push_str("- id: agent-default-model\n");
        out.push_str("  config:\n");
        out.push_str(&format!("    provider: {rendered_provider}\n"));
        out.push_str(&format!("    model: {quoted_model}\n"));
        if let Some(effort) = effort {
            out.push_str(&format!("    reasoningEffort: {}\n", yaml_effort(&effort)?));
        }
    }
    // For review_only Runs, disable every user MCP client entry before
    // inserting Polyclave's own turn-scoped `mcp-polyclave` server. Verified
    // against installed `@deepseek-ai/cordis-plugin-include/src/patch.ts:111-170`
    // and `@deepseek-ai/dsh-app-boot/src/profile-context.ts:75-81`: `--patch`
    // overlays are concatenated in argv order, `insert` mounts each entry by
    // `id` into `entries`, and a later `{ id, disabled: true }` patch sets
    // `target.disabled = true` on that earlier-inserted entry, which
    // `@deepseek-ai/cordis-plugin-loader/src/config/entry.ts:109-150` skips.
    for id in &user_mcp_ids {
        let rendered_id = yaml_entry_id(id)?;
        out.push_str(&format!("- id: {rendered_id}\n  disabled: true\n"));
    }
    if let Some((url, token)) = mcp {
        let url = url.trim();
        if url.is_empty() || token.trim().is_empty() {
            return Err(Error::Invalid);
        }
        let quoted_url = yaml_quote(url)?;
        let quoted_auth = yaml_quote(&format!("Bearer {token}"))?;
        out.push_str("- insert:\n");
        out.push_str("    - id: mcp-polyclave\n");
        out.push_str("      name: '@deepseek-ai/dsh-mcp-client'\n");
        out.push_str("      config:\n");
        out.push_str("        transport: streamable-http\n");
        out.push_str("        serverName: polyclave\n");
        out.push_str(&format!("        url: {quoted_url}\n"));
        out.push_str("        headers:\n");
        out.push_str(&format!("          Authorization: {quoted_auth}\n"));
        out.push_str("        startupTimeoutMs: 5000\n");
        out.push_str("        failOnStartupError: true\n");
    }
    Ok(out)
}

/// Arguments for `dsh --profile headless`. Launcher flags (`--profile`,
/// optional `--patch` layers) precede headless app flags.
pub fn dsh_args(roots: &[PathBuf], thread: Option<&str>) -> Vec<OsString> {
    dsh_args_with_patches(&[], roots, thread)
}

pub fn dsh_args_with_patch(
    patch: Option<&Path>,
    roots: &[PathBuf],
    thread: Option<&str>,
) -> Vec<OsString> {
    match patch {
        Some(patch) => dsh_args_with_patches(&[patch], roots, thread),
        None => dsh_args_with_patches(&[], roots, thread),
    }
}

pub fn dsh_args_with_patches(
    patches: &[&Path],
    roots: &[PathBuf],
    thread: Option<&str>,
) -> Vec<OsString> {
    dsh_args_with_mode(patches, roots, thread, "workspace-write")
}

/// Arguments for a `dsh --profile headless` Reviewer Run under Polyclave's
/// outer host-verified Seatbelt.
///
/// Uses `danger-full-access` so `dsh-bash-sandbox` runs shell commands directly
/// under the outer Seatbelt instead of spawning a nested `sandbox-exec` (which
/// macOS Seatbelt rejects). Only used on the externally isolated reviewer path
/// (`dsh_command_from` fails closed without `WorkerIsolation`), where the outer
/// Seatbelt keeps the worktree and `.git` read-only and the reviewer overlay
/// disables `tool-fs` mutations.
pub fn dsh_reviewer_args_with_patches(patches: &[&Path], thread: Option<&str>) -> Vec<OsString> {
    dsh_args_with_mode(patches, &[], thread, "danger-full-access")
}

fn dsh_args_with_mode(
    patches: &[&Path],
    roots: &[PathBuf],
    thread: Option<&str>,
    permission_mode: &str,
) -> Vec<OsString> {
    let mut args = vec!["--profile".into(), "headless".into()];
    for patch in patches {
        push_option(&mut args, "--patch", patch);
    }
    args.extend(
        [
            "--json",
            "--permission-mode",
            permission_mode,
            "--approval-policy",
            "never",
        ]
        .map(OsString::from),
    );
    for root in roots {
        push_option(&mut args, "--add-dir", root);
    }
    if let Some(thread) = thread {
        push_option(&mut args, "--session-id", thread);
    }
    args.push("-".into());
    args
}

pub fn dsh_worker(
    ctx: &WorkerContext<'_>,
    isolation: Option<&dyn WorkerIsolation>,
) -> Result<WorkerCommand, Error> {
    dsh_worker_from(ctx, isolation, dsh_user_home().as_deref())
}

/// Variant of `dsh_worker` with an explicit user `DSH_HOME` for deterministic tests.
pub fn dsh_worker_from(
    ctx: &WorkerContext<'_>,
    isolation: Option<&dyn WorkerIsolation>,
    user_dsh_home: Option<&Path>,
) -> Result<WorkerCommand, Error> {
    dsh_command_from(ctx, isolation, user_dsh_home, false)
}

/// Builds a confined read-only `dsh` Reviewer command.
pub fn dsh_reviewer(
    ctx: &WorkerContext<'_>,
    isolation: Option<&dyn WorkerIsolation>,
) -> Result<WorkerCommand, Error> {
    dsh_reviewer_from(ctx, isolation, dsh_user_home().as_deref())
}

/// Variant of [`dsh_reviewer`] with an explicit user `DSH_HOME` for deterministic tests.
pub fn dsh_reviewer_from(
    ctx: &WorkerContext<'_>,
    isolation: Option<&dyn WorkerIsolation>,
    user_dsh_home: Option<&Path>,
) -> Result<WorkerCommand, Error> {
    dsh_command_from(ctx, isolation, user_dsh_home, true)
}

fn dsh_command_from(
    ctx: &WorkerContext<'_>,
    isolation: Option<&dyn WorkerIsolation>,
    user_dsh_home: Option<&Path>,
    review_only: bool,
) -> Result<WorkerCommand, Error> {
    let isolation = isolation.ok_or(Error::IsolationUnavailable(Vendor::Dsh))?;
    let paths = roots(ctx)?;
    let user_patch = dsh_user_headless_patch_from(user_dsh_home);
    let mut yaml = render_dsh_patch_yaml_internal(
        Some((ctx.mcp_url, ctx.token)),
        dsh_model_override(ctx.model),
        ctx.reasoning_effort,
        user_patch.as_deref(),
        review_only,
    )?;
    if review_only {
        // Under Polyclave's outer host-verified Seatbelt, dsh uses
        // `danger-full-access` so its shell runs without nested `sandbox-exec`.
        // Cordis `--patch` replaces `target.config` wholesale
        // (`@deepseek-ai/cordis-plugin-include/src/patch.ts`), so restate all
        // `tool-fs` tool switches (`@deepseek-ai/dsh-tool-fs/src/index.ts`):
        // keep `read` and `readImage` enabled while disabling the three
        // file-mutation tools (`write`, `edit`, `applyPatch`); schemastery
        // supplies the numeric read-cap defaults. Outer Seatbelt remains the
        // real write barrier for the worktree and `.git`.
        yaml.push_str(
            "- id: tool-fs\n  config:\n    read: true\n    readImage: true\n    write: false\n    edit: false\n    applyPatch: false\n",
        );
    }
    let staging_tmp = prepare_staging_tmp_dir(&paths[1])?;
    let executable = resolve_cli_binary(ctx.executable)?;
    let scratch = prepare_worker_scratch_dir(ctx.state_dir, ctx.turn_id)?;
    let patch = tmp_dsh_patch_path(ctx.state_dir, ctx.turn_id);
    // The user's own headless profile layer (model and provider definitions,
    // key names only) goes before Polyclave's overlay, so the overlay wins.
    let mut patches: Vec<&Path> = Vec::new();
    if let Some(ref user_patch) = user_patch {
        patches.push(user_patch.as_path());
    }
    patches.push(&patch);
    let args = if review_only {
        dsh_reviewer_args_with_patches(&patches, ctx.thread)
    } else {
        let dsh_roots = [paths[0].clone(), staging_tmp];
        dsh_args_with_patches(&patches, &dsh_roots, ctx.thread)
    };
    let isolation_roots = [paths[0].clone(), paths[1].clone(), scratch.clone()];
    let (executable, args) = if review_only {
        isolation.verified_reviewer_command_for(
            Vendor::Dsh,
            &executable,
            &args,
            &isolation_roots,
            Some(&patch),
            ctx.mcp_url,
        )?
    } else {
        isolation.verified_worker_command_for(
            Vendor::Dsh,
            &executable,
            &args,
            &isolation_roots,
            Some(&patch),
            ctx.mcp_url,
        )?
    };
    let isolated_home = prepare_isolated_home_from(ctx.state_dir, Vendor::Dsh, user_dsh_home)?;
    // Only write the token-bearing overlay once the run can actually start.
    write_private_file(&patch, yaml.as_bytes())?;
    let mut env = base_environment();
    apply_temp_dir_env(&scratch, &mut env, &[])?;
    if review_only {
        apply_reviewer_build_env(&scratch, &mut env)?;
    }
    env.push(("DSH_HOME".into(), isolated_home.into_os_string()));
    // `dsh` authenticates MCP through the overlay's Authorization header, so the
    // token never reaches the environment of the tools it runs.
    let permission_mode = if review_only {
        "danger-full-access"
    } else {
        "workspace-write"
    };
    env.push(("DSH_PERMISSION_MODE".into(), permission_mode.into()));
    Ok(WorkerCommand {
        executable,
        args,
        env,
        cwd: paths[0].clone(),
    })
}

/// A `dsh` `final` event completes successfully only when `reason` is an object
/// whose `kind` is exactly `completed`. `reason: null`, a missing reason, a
/// string reason, an error kind and any unknown kind all fail closed.
pub fn dsh_final_completed(final_event: &Value) -> bool {
    final_event
        .get("reason")
        .and_then(|reason| reason.get("kind"))
        .and_then(Value::as_str)
        == Some("completed")
}

/// The failure detail a `dsh` `final` event carries: `reason.error.message`
/// first, then the event's `text`.
pub fn dsh_final_failure_text(final_event: &Value) -> Option<&str> {
    final_event
        .get("reason")
        .and_then(|reason| reason.get("error"))
        .and_then(|error| error.get("message"))
        .and_then(Value::as_str)
        .or_else(|| final_event.get("text").and_then(Value::as_str))
}

/// The model to pin in the overlay: `None` for an unset, empty, whitespace-only
/// or `"default"` model, matching the Hub and reviewer paths.
pub fn dsh_model_override(model: Option<&str>) -> Option<&str> {
    model
        .map(str::trim)
        .filter(|model| !model.is_empty() && *model != "default")
}

pub fn parse_dsh(line: &str) -> Option<AgentEvent> {
    let v: Value = serde_json::from_str(line).ok()?;
    match v["type"].as_str()? {
        // Real `dsh --profile headless --json` events (@deepseek-ai/dsh-headless/lib/json-stream)
        "session" => {
            let id = v["sessionId"]
                .as_str()
                .or_else(|| v["session_id"].as_str())?;
            (!id.is_empty()).then(|| AgentEvent::Session { id: id.into() })
        }
        "thinking" => {
            let text = v["text"].as_str()?.to_owned();
            (!text.is_empty()).then_some(AgentEvent::ReasoningDelta { text })
        }
        "text" => {
            let text = v["text"].as_str()?.to_owned();
            (!text.is_empty()).then_some(AgentEvent::TextDelta { text })
        }
        "final" => Some(AgentEvent::Finished {
            success: dsh_final_completed(&v),
        }),
        "error" => Some(AgentEvent::Finished { success: false }),
        // Compatibility events
        "session.started" | "init" => Some(AgentEvent::Session {
            id: v["session_id"].as_str()?.into(),
        }),
        "thread.started" => Some(AgentEvent::Session {
            id: v["thread_id"].as_str()?.into(),
        }),
        "item.completed" => {
            let item = &v["item"];
            let text = item["text"].as_str()?.to_owned();
            if text.is_empty() {
                return None;
            }
            match item["type"].as_str()? {
                "agent_message" | "message" | "assistant_message" => {
                    Some(AgentEvent::TextDelta { text })
                }
                "reasoning" | "thinking" => Some(AgentEvent::ReasoningDelta { text }),
                _ => None,
            }
        }
        "message.delta" | "text.delta" => {
            let text = v["delta"]
                .as_str()
                .or_else(|| v["text"].as_str())?
                .to_owned();
            (!text.is_empty()).then_some(AgentEvent::TextDelta { text })
        }
        "reasoning.delta" | "thinking.delta" => {
            let text = v["delta"]
                .as_str()
                .or_else(|| v["text"].as_str())?
                .to_owned();
            (!text.is_empty()).then_some(AgentEvent::ReasoningDelta { text })
        }
        "assistant" => {
            let text = v["content"]
                .as_str()
                .or_else(|| v["text"].as_str())?
                .to_owned();
            (!text.is_empty()).then_some(AgentEvent::TextDelta { text })
        }
        "turn.completed" | "run.completed" => Some(AgentEvent::Finished { success: true }),
        "turn.failed" | "run.failed" => Some(AgentEvent::Finished { success: false }),
        "result" => {
            let is_error = v["is_error"]
                .as_bool()
                .or_else(|| v["status"].as_str().map(|s| s != "success"))
                .unwrap_or(false);
            Some(AgentEvent::Finished { success: !is_error })
        }
        _ => None,
    }
}

#[cfg(test)]
mod reviewer_mcp_tests {
    use super::*;

    #[test]
    fn collect_dsh_mcp_client_ids_handles_insert_flow_groups_and_hindsight_allowlist() {
        let patch = "\
---
# user headless patch
- id: agent-default-model
  config:
    provider: deepseek-official
    model: deepseek-flash
    reasoningEffort: low
- insert:
    - id: cc-switch-mcp-polyclave
      name: '@deepseek-ai/dsh-mcp-client'
      config:
        transport: streamable-http
        serverName: polyclave
        url: http://127.0.0.1:9001/mcp
    - id: cc-switch-mcp-hindsight
      name: '@deepseek-ai/dsh-mcp-client'
      config:
        transport: streamable-http
        serverName: hindsight
    - {id: cc-switch-mcp-runpod, name: \"@deepseek-ai/dsh-mcp-client\", config: {serverName: runpod}}
    - id: nested-group
      group: true
      config:
        - id: grouped-mcp
          name: '@deepseek-ai/dsh-mcp-client'
          config:
            serverName: github
- id: system-prompt
  config:
    personaPrefix: \"\"
    note: |
      multiline block scalar
      with colons: here
- id: headless-runner
  config:
    task: !!js ctx.headlessStartup.task
...
";
        let ids = collect_dsh_mcp_client_ids(patch).unwrap();
        assert_eq!(
            ids,
            vec![
                "cc-switch-mcp-polyclave",
                "cc-switch-mcp-runpod",
                "grouped-mcp",
            ]
        );
    }

    #[test]
    fn render_reviewer_overlay_disables_user_mcp_entries_and_keeps_polyclave_and_hindsight() {
        let dir = tempfile::tempdir().unwrap();
        let patch = dir.path().join("cordis.patch.yml");
        std::fs::write(
            &patch,
            "\
- insert:
    - id: cc-switch-mcp-polyclave
      name: '@deepseek-ai/dsh-mcp-client'
      config:
        serverName: polyclave
    - id: cc-switch-mcp-hindsight
      name: '@deepseek-ai/dsh-mcp-client'
      config:
        serverName: hindsight
    - id: cc-switch-mcp-runpod
      name: '@deepseek-ai/dsh-mcp-client'
      config:
        serverName: runpod
    - id: nested-mcp-group
      group: true
      config:
        - id: cc-switch-mcp-github
          name: '@deepseek-ai/dsh-mcp-client'
          config:
            serverName: github
",
        )
        .unwrap();

        let reviewer_yaml = render_dsh_patch_yaml_internal(
            Some(("http://127.0.0.1:4310/mcp", "tok")),
            Some("deepseek-official/deepseek-flash"),
            Some(ReasoningEffort::Max),
            Some(&patch),
            true,
        )
        .unwrap();
        let insert_pos = reviewer_yaml
            .find("- insert:\n    - id: mcp-polyclave\n")
            .expect("mcp-polyclave insert");
        for id in [
            "cc-switch-mcp-polyclave",
            "cc-switch-mcp-runpod",
            "cc-switch-mcp-github",
        ] {
            let row = format!("- id: {id}\n  disabled: true\n");
            let pos = reviewer_yaml
                .find(&row)
                .unwrap_or_else(|| panic!("missing {row} in:\n{reviewer_yaml}"));
            assert!(pos < insert_pos);
        }
        assert!(!reviewer_yaml.contains("- id: mcp-polyclave\n  disabled: true"));
        assert!(!reviewer_yaml.contains("- id: cc-switch-mcp-hindsight\n  disabled: true"));

        let worker_yaml = render_dsh_patch_yaml_for_profile(
            Some(("http://127.0.0.1:4310/mcp", "tok")),
            Some("deepseek-official/deepseek-flash"),
            Some(ReasoningEffort::Max),
            Some(&patch),
        )
        .unwrap();
        assert!(!worker_yaml.contains("disabled: true"));
    }

    #[test]
    fn collect_dsh_mcp_client_ids_handles_group_by_name_without_group_flag() {
        let patch = "\
- insert:
    - id: g-builtin
      name: cordis:group
      config:
        - id: sneaky-1
          name: '@deepseek-ai/dsh-mcp-client'
          config:
            serverName: runpod
    - id: g-pkg
      name: '@deepseek-ai/cordis-plugin-group'
      config:
        - id: sneaky-2
          name: '@deepseek-ai/dsh-mcp-client'
    - id: g-short
      name: cordis-plugin-group
      config:
        - id: sneaky-3
          name: '@deepseek-ai/dsh-mcp-client'
    - id: g-hindsight-only
      name: cordis:group
      config:
        - id: mem
          name: '@deepseek-ai/dsh-mcp-client'
          config:
            serverName: hindsight
";
        let ids = collect_dsh_mcp_client_ids(patch).unwrap();
        assert_eq!(ids, vec!["g-builtin", "g-pkg", "g-short"]);

        // An unnamed group-by-name containing a disallowed MCP client cannot be
        // disabled by id and must fail closed.
        let unnamed = "\
- insert:
    - name: cordis:group
      config:
        - id: sneaky
          name: '@deepseek-ai/dsh-mcp-client'
";
        assert!(matches!(
            collect_dsh_mcp_client_ids(unnamed),
            Err(Error::DshProfileUnparsable)
        ));
    }

    #[test]
    fn collect_dsh_mcp_client_ids_handles_top_level_group_config_replacement() {
        let patch = "\
- id: g
  config:
    - id: sneaky
      name: '@deepseek-ai/dsh-mcp-client'
      config:
        serverName: runpod
- id: g-mem
  config:
    - id: mem
      name: '@deepseek-ai/dsh-mcp-client'
      config:
        serverName: hindsight
";
        let ids = collect_dsh_mcp_client_ids(patch).unwrap();
        assert_eq!(ids, vec!["g"]);
    }

    #[test]
    fn collect_dsh_mcp_client_ids_preserves_quoted_id_whitespace() {
        let dir = tempfile::tempdir().unwrap();
        let patch = dir.path().join("cordis.patch.yml");
        std::fs::write(
            &patch,
            "\
- insert:
    - id: ' sneaky '
      name: '@deepseek-ai/dsh-mcp-client'
      config:
        serverName: runpod
",
        )
        .unwrap();

        let ids = collect_dsh_mcp_client_ids(&std::fs::read_to_string(&patch).unwrap()).unwrap();
        assert_eq!(ids, vec![" sneaky "]);

        let overlay = render_dsh_patch_yaml_internal(
            Some(("http://127.0.0.1:4310/mcp", "tok")),
            None,
            None,
            Some(&patch),
            true,
        )
        .unwrap();
        assert!(
            overlay.contains("- id: \" sneaky \"\n  disabled: true\n"),
            "overlay must preserve exact quoted whitespace id:\n{overlay}"
        );
    }

    #[test]
    fn collect_dsh_mcp_client_ids_handles_dsh_mcp_manager_and_rejects_cordis_include() {
        let mgr_patch = "\
- insert:
    - id: mgr-disallowed
      name: '@deepseek-ai/dsh-mcp-manager'
      config:
        servers:
          runpod:
            transport: stdio
            command: npx
    - id: mgr-hindsight-only
      name: '@deepseek-ai/dsh-mcp-manager'
      config:
        servers:
          hindsight:
            transport: streamable-http
            url: http://127.0.0.1:9002/mcp
";
        let ids = collect_dsh_mcp_client_ids(mgr_patch).unwrap();
        assert_eq!(ids, vec!["mgr-disallowed"]);

        let retarget_patch = "\
- insert:
    - id: my-mcp
      name: '@deepseek-ai/dsh-mcp-client'
      config:
        serverName: hindsight
- id: my-mcp
  config:
    serverName: runpod
";
        assert_eq!(
            collect_dsh_mcp_client_ids(retarget_patch).unwrap(),
            vec!["my-mcp"]
        );

        for inc in [
            "- insert:\n    - id: inc\n      name: cordis:include\n      config:\n        patches: []\n",
            "- insert:\n    - id: inc\n      name: '@deepseek-ai/cordis-plugin-include'\n      config:\n        initial: []\n",
            "- insert:\n    - id: inc\n      name: cordis-plugin-include\n      config:\n        path: ./extra.yml\n",
        ] {
            assert!(
                matches!(
                    collect_dsh_mcp_client_ids(inc),
                    Err(Error::DshProfileUnparsable)
                ),
                "expected DshProfileUnparsable for:\n{inc}"
            );
        }
    }

    #[test]
    fn collect_dsh_mcp_client_ids_fails_closed_on_unparsable_or_ambiguous_yaml() {
        for bad in [
            "- insert: [unterminated\n",
            "id: foo\nname: '@deepseek-ai/dsh-mcp-client'\n",
            "- insert:\n    - name: '@deepseek-ai/dsh-mcp-client'\n",
            "- insert: [{? id: sneaky, ? name: '@deepseek-ai/dsh-mcp-client'}]\n",
            "- *alias\n",
            "- id: a\n  <<: *base\n",
            "- id: a\n  name: !!js \"'@deepseek-ai/dsh-mcp-client'\"\n",
            "- id: 'unterminated\n",
            "\t- id: tabbed\n",
        ] {
            assert!(
                matches!(
                    collect_dsh_mcp_client_ids(bad),
                    Err(Error::DshProfileUnparsable)
                ),
                "expected DshProfileUnparsable for:\n{bad}"
            );
        }
    }
}
