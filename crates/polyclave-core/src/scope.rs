use crate::{
    mirror::{ensure_real, validate_oid},
    GitError,
};
use polyclave_os::resolve_cli_binary;
use serde::{Deserialize, Serialize};
use std::{
    path::{Component, Path},
    process::{Command, Output, Stdio},
};

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ScopeCheckResult {
    pub allowed: bool,
    pub violations: Vec<String>,
}

/// Run `git diff --name-only <base_sha>..<head_sha>` against the authoritative
/// mirror and validate every changed path against `touched_paths` glob/prefix rules.
pub fn check_touched_paths(
    mirror: &Path,
    base_sha: &str,
    head_sha: &str,
    touched_paths: &[String],
) -> Result<ScopeCheckResult, GitError> {
    let changed = read_touched_paths(mirror, base_sha, head_sha)?;
    Ok(validate_touched_paths(&changed, touched_paths))
}

/// Read changed paths from the authoritative mirror for a commit range.
pub fn read_touched_paths(
    mirror: &Path,
    base_sha: &str,
    head_sha: &str,
) -> Result<Vec<String>, GitError> {
    ensure_real(mirror)?;
    validate_oid(base_sha)?;
    validate_oid(head_sha)?;

    let git = resolve_cli_binary(Path::new("git"))?;
    let range = format!("{base_sha}..{head_sha}");
    let mut cmd = Command::new(&git);
    for (key, _) in std::env::vars_os() {
        if key
            .to_string_lossy()
            .to_ascii_uppercase()
            .starts_with("GIT_")
        {
            cmd.env_remove(key);
        }
    }
    let output = cmd
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_ALLOW_PROTOCOL", "file")
        .env("GIT_NO_LAZY_FETCH", "1")
        .env("GIT_NO_REPLACE_OBJECTS", "1")
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .arg("-C")
        .arg(mirror)
        .args(touched_paths_args(&range))
        .output()?;

    parse_touched_paths(output)
}

pub(crate) fn touched_paths_args(range: &str) -> [&str; 8] {
    [
        "diff",
        "--no-ext-diff",
        "--no-textconv",
        // A move must leave two records: both deletion and addition need scope.
        "--no-renames",
        "--name-only",
        "-z",
        range,
        "--",
    ]
}

pub(crate) fn parse_touched_paths(output: Output) -> Result<Vec<String>, GitError> {
    if !output.status.success() {
        return Err(GitError::Command("diff touched paths on mirror"));
    }

    let raw = std::str::from_utf8(&output.stdout)
        .map_err(|_| GitError::Invalid("non-Unicode path in diff"))?;
    if !raw.is_empty() && !raw.ends_with('\0') {
        return Err(GitError::Invalid("incomplete path record in diff"));
    }
    raw.split_terminator('\0')
        .map(|path| {
            if path.is_empty() {
                Err(GitError::Invalid("empty path record in diff"))
            } else {
                Ok(path.to_owned())
            }
        })
        .collect()
}

/// Validate a list of changed paths against `touched_paths` glob/prefix rules.
pub fn validate_touched_paths(
    changed_paths: &[String],
    touched_paths: &[String],
) -> ScopeCheckResult {
    let rules: Vec<_> = touched_paths
        .iter()
        .map(|rule| normalize_rule(rule))
        .collect();
    let mut violations = Vec::new();
    for path in changed_paths {
        let allowed = is_literal_path(path) && rules.iter().any(|rule| matches_rule(path, rule));
        if !allowed {
            violations.push(path.clone());
        }
    }
    ScopeCheckResult {
        allowed: !changed_paths.is_empty() && violations.is_empty(),
        violations,
    }
}

// Git -z reports literal, repository-relative names. Keep the broker's portable
// path boundary at review too; never turn a literal backslash into a directory.
pub(crate) fn is_literal_path(path: &str) -> bool {
    !path.is_empty()
        && !path.contains(['\\', '\0', ':'])
        && path.split('/').all(|part| !part.is_empty() && !matches!(part, "." | ".."))
        && Path::new(path).components().all(|component| {
            matches!(component, Component::Normal(name) if !name.eq_ignore_ascii_case(".git"))
        })
}

// Only policy syntax accepts separator and leading-prefix aliases.
fn normalize_rule(raw: &str) -> String {
    let replaced = raw.replace('\\', "/");
    replaced
        .strip_prefix("./")
        .unwrap_or(&replaced)
        .trim_start_matches('/')
        .to_owned()
}

pub fn extract_out_of_scope_instruction_paths(
    repo_cwd: &Path,
    instructions: &str,
    allowed_paths: &[String],
) -> Vec<String> {
    if allowed_paths.is_empty() {
        return Vec::new();
    }
    let mut candidates = Vec::new();
    for token in instructions.split(|c: char| c.is_whitespace() || "'\"`()[]{}<>,;".contains(c)) {
        let mut path = token.trim_end_matches(['.', ',', ':', ';']);
        if let Some((before, frag)) = path.split_once("#L") {
            if !frag.is_empty() {
                path = before;
            }
        }
        for _ in 0..2 {
            if let Some((prefix, suffix)) = path.rsplit_once(':') {
                if !suffix.is_empty() && suffix.bytes().all(|b| b.is_ascii_digit()) {
                    path = prefix;
                } else {
                    break;
                }
            }
        }
        while let Some(rest) = path.strip_prefix("./") {
            path = rest;
        }
        if path.is_empty()
            || path.starts_with(['/', '-'])
            || path.contains("..")
            || path.contains(['\0', '\\'])
            || path.contains(':')
        {
            continue;
        }
        let extensions = [
            ".rs", ".ts", ".mjs", ".js", ".md", ".toml", ".json", ".yml", ".yaml", ".sh", ".sql",
            ".css", ".html", ".lock",
        ];
        if !path.contains('/') && !extensions.iter().any(|ext| path.ends_with(ext)) {
            continue;
        }
        let first = path.split('/').next().unwrap_or("");
        if !repo_cwd.join(path).exists()
            && !(path.contains('/')
                && ![".git", "target", "node_modules"].contains(&first)
                && repo_cwd.join(first).is_dir())
        {
            continue;
        }
        if !candidates.iter().any(|p| p == path) {
            candidates.push(path.to_owned());
        }
    }
    validate_touched_paths(&candidates, allowed_paths).violations
}

pub fn rules_overlap(rule_a: &str, rule_b: &str) -> bool {
    fn prefix(rule: &str) -> String {
        let rule = normalize_rule(rule);
        let rule = rule
            .strip_suffix("/**")
            .or_else(|| rule.strip_suffix("/*"))
            .or_else(|| rule.strip_suffix('*'))
            .unwrap_or(&rule);
        rule.trim_end_matches('/').to_owned()
    }
    let norm_a = normalize_rule(rule_a);
    let norm_b = normalize_rule(rule_b);
    let norm_a = norm_a.trim_end_matches('/');
    let norm_b = norm_b.trim_end_matches('/');
    if ["*", "**"].contains(&norm_a) || ["*", "**"].contains(&norm_b) {
        return true;
    }
    let a = prefix(norm_a);
    let b = prefix(norm_b);
    if a.is_empty() || b.is_empty() {
        return false;
    }
    matches_touched_rule(&a, norm_b)
        || matches_touched_rule(&a, &b)
        || matches_touched_rule(&b, norm_a)
        || matches_touched_rule(&b, &a)
        || a == b
        || a.starts_with(&format!("{b}/"))
        || b.starts_with(&format!("{a}/"))
}

pub(crate) fn matches_touched_rule(path: &str, rule: &str) -> bool {
    is_literal_path(path) && matches_rule(path, &normalize_rule(rule))
}

fn matches_rule(path: &str, rule: &str) -> bool {
    if rule.is_empty() {
        return false;
    }
    if !rule.contains(['*', '?', '[']) {
        return path
            .strip_prefix(rule)
            .is_some_and(|rest| rest.is_empty() || rule.ends_with('/') || rest.starts_with('/'));
    }

    // State i means the current pattern prefix matches the first i components.
    // Keep a single row, not a recursive stack or a path × pattern matrix.
    let components: Vec<_> = path.split('/').collect();
    let mut state = vec![false; components.len() + 1];
    state[0] = true;
    let mut parts = rule.split('/').peekable();
    while let Some(part) = parts.next() {
        if part == "**" {
            if parts.peek().is_none() {
                // A trailing dir/** needs at least one child, not a file named dir.
                return state[..components.len()].contains(&true);
            }
            match_many(&mut state);
        } else {
            match_one(&mut state, &components, |name| matches_name(name, part));
        }
    }
    state[components.len()]
}

// A wildcard consumes zero or more whole units: components for **, chars for *.
fn match_many(state: &mut [bool]) {
    for i in 1..state.len() {
        state[i] |= state[i - 1];
    }
}

fn match_one<T>(state: &mut [bool], input: &[T], accepts: impl Fn(&T) -> bool) {
    for i in (0..input.len()).rev() {
        state[i + 1] = state[i] && accepts(&input[i]);
    }
    state[0] = false;
}

fn matches_name(name: &str, pattern: &str) -> bool {
    if !pattern.contains(['*', '?', '[']) {
        return pattern == name;
    }
    let chars: Vec<_> = name.chars().collect();
    let mut state = vec![false; chars.len() + 1];
    state[0] = true;
    let pattern: Vec<_> = pattern.chars().collect();
    let mut rest = pattern.as_slice();
    while let Some((&token, tail)) = rest.split_first() {
        rest = tail;
        match token {
            '*' => match_many(&mut state),
            '?' => match_one(&mut state, &chars, |_| true),
            '[' => {
                let negated = matches!(rest.first(), Some('!' | '^'));
                if negated {
                    rest = &rest[1..];
                }
                // A leading ] inside the class is a literal.
                let Some(end) = (1..rest.len()).find(|&i| rest[i] == ']') else {
                    return false;
                };
                let class = &rest[..end];
                match_one(&mut state, &chars, |ch| in_class(class, *ch) != negated);
                rest = &rest[end + 1..];
            }
            literal => match_one(&mut state, &chars, |ch| *ch == literal),
        }
    }
    state[chars.len()]
}

fn in_class(mut class: &[char], ch: char) -> bool {
    while let Some((&first, tail)) = class.split_first() {
        if let ['-', last, rest @ ..] = tail {
            if (first..=*last).contains(&ch) {
                return true;
            }
            class = rest;
        } else {
            if first == ch {
                return true;
            }
            class = tail;
        }
    }
    false
}

#[cfg(test)]
mod dispatch_warning_tests {
    use super::*;
    #[test]
    fn normalized_and_globbed_rules_overlap() {
        for (a, b) in [
            ("./*", "DESIGN.md"),
            ("/**", "a"),
            ("crates/*/src/**", "crates/polyclave-core/src/**"),
        ] {
            assert!(rules_overlap(a, b), "{a} vs {b}");
            assert!(rules_overlap(b, a), "{b} vs {a}");
        }
    }

    #[test]
    fn instruction_paths_strip_anchors_and_reject_colons() {
        let repo = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .parent()
            .unwrap();
        let allowed = vec!["crates/polyclave-core/**".to_owned()];
        assert_eq!(
            extract_out_of_scope_instruction_paths(
                repo,
                "DESIGN.md#L10 C:/Windows/System32/file.rs C:foo.rs crates/foo:bar.rs",
                &allowed
            ),
            vec!["DESIGN.md"]
        );
    }
    #[test]
    fn instruction_paths_and_rule_overlap() {
        let repo = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .parent()
            .unwrap();
        let allowed = vec!["crates/polyclave-core/**".to_owned()];
        assert_eq!(extract_out_of_scope_instruction_paths(repo, "DESIGN.md crates/polyclave-hub/src/lib.rs:10 dot/batch7 origin/main crates/polyclave-core/src/lib.rs", &allowed), vec!["DESIGN.md", "crates/polyclave-hub/src/lib.rs"]);
        assert!(rules_overlap(
            "crates/polyclave-core/**",
            "crates/polyclave-core/src/*"
        ));
        assert!(!rules_overlap(
            "crates/polyclave-core/**",
            "crates/polyclave-hub/**"
        ));
        assert!(rules_overlap("**", "anything"));
        assert!(rules_overlap(
            "crates/polyclave-core",
            "crates/polyclave-core/src/lib.rs"
        ));
        assert!(extract_out_of_scope_instruction_paths(repo, "DESIGN.md", &[]).is_empty());
        assert_eq!(extract_out_of_scope_instruction_paths(repo, "'./DESIGN.md:42:7', DESIGN.md; https://example.com/a.rs ../DESIGN.md /DESIGN.md -DESIGN.md foo\\bar.rs", &allowed), vec!["DESIGN.md"]);
    }
}

#[cfg(test)]
mod tests;
