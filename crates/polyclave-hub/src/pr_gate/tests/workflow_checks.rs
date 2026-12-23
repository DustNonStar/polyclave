use super::*;

const NAMED_TEST_TEE: &str = r#" | tee "$RUNNER_TEMP/named-test.log""#;
const NAMED_TEST_GUARD: &str = r#"grep -qE '^test result: ok\. [1-9][0-9]* passed;' "$RUNNER_TEMP/named-test.log" || { echo "no test ran: the named test matched nothing, or its summary could not be read"; exit 1; }"#;
// Prepares the hosted macOS runner and checks nothing, so only CI runs it.
const REMOVE_CHROME_UPDATER: &str = r#"find "/Applications/Google Chrome.app" -maxdepth 8 -name "GoogleUpdater.app" -print -prune -exec rm -rf {} +"#;
const SPLIT_TEST_SET: [&str; 3] = [
    "cargo test --locked --workspace --exclude polyclaved --exclude polyclave-hub",
    "cargo test --locked -p polyclaved",
    "cargo test --locked -p polyclave-hub",
];

fn compare_workflow_and_host_checks(
    check_yml: &str,
    privacy_yml: &str,
    sandboxed: &[HostCheckCommand],
    skipped: &[(HostCheckCommand, &str)],
) -> std::result::Result<(), String> {
    let mut expected_from_workflows = Vec::new();
    let lines: Vec<&str> = check_yml.lines().collect();
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i];
        let indent = line.len() - line.trim_start().len();
        let trimmed = line.trim();
        let after_run = trimmed
            .strip_prefix("- run:")
            .or_else(|| trimmed.strip_prefix("run:"));
        if let Some(rest) = after_run {
            let block_anchor_indent = if trimmed.starts_with("- run:") {
                indent + 2
            } else {
                indent
            };
            let rest = rest.trim();
            if matches!(rest, "|" | "|-" | "|+") {
                i += 1;
                while i < lines.len() {
                    let sub = lines[i];
                    let sub_trimmed = sub.trim();
                    if sub_trimmed.is_empty() {
                        i += 1;
                        continue;
                    }
                    let sub_indent = sub.len() - sub.trim_start().len();
                    if sub_indent <= block_anchor_indent {
                        break;
                    }
                    if !sub_trimmed.starts_with('#')
                        && !sub_trimmed.starts_with("rustup ")
                        && !sub_trimmed.starts_with("npm ci")
                        && sub_trimmed != REMOVE_CHROME_UPDATER
                    {
                        expected_from_workflows.push(sub_trimmed.to_owned());
                    }
                    i += 1;
                }
                continue;
            } else if !rest.is_empty()
                && !rest.starts_with("npm ci")
                && !rest.starts_with("rustup ")
                && rest != REMOVE_CHROME_UPDATER
            {
                expected_from_workflows.push(rest.to_owned());
            }
        }
        i += 1;
    }
    // A step that names a test carries the guard that fails it when nothing ran.
    // Only that exact pair reduces to the plain command compared below.
    let mut commands = Vec::new();
    let mut remaining = expected_from_workflows.into_iter();
    while let Some(line) = remaining.next() {
        let guarded = line.strip_suffix(NAMED_TEST_TEE);
        if guarded.is_some() && remaining.next().as_deref() != Some(NAMED_TEST_GUARD) {
            return Err(format!("named test step lost its guard: {line:?}"));
        }
        let command = guarded.unwrap_or(&line).to_owned();
        let mut words = command.split_whitespace().map(str::to_owned);
        let program = words.next().unwrap_or_default();
        match (
            guarded.is_some(),
            test_summary::names_a_test(&program, &words.collect::<Vec<_>>()),
        ) {
            (false, true) => return Err(format!("named test step has no guard: {command:?}")),
            (true, false) => return Err(format!("guarded step names no test: {command:?}")),
            _ => {}
        }
        commands.push(command);
    }
    // CI runs the workspace tests as three jobs. Only the exact complementary set
    // reduces to the workspace command; a partial or altered set is compared as is.
    if let [Some(rest), Some(daemon), Some(hub)] =
        SPLIT_TEST_SET.map(|part| commands.iter().position(|command| command == part))
    {
        commands[rest] = "cargo test --locked --workspace".to_owned();
        // One occurrence each, so a duplicated job stays behind and fails.
        // The later one goes first and leaves the other index in place.
        commands.remove(daemon.max(hub));
        commands.remove(daemon.min(hub));
    }
    let mut expected_from_workflows = commands;
    if !privacy_yml.contains("scripts/privacy-scan.sh") {
        return Err("privacy-scan.yml missing scripts/privacy-scan.sh".to_owned());
    }
    expected_from_workflows.push("scripts/privacy-scan.sh".to_owned());

    let cmd_str = |c: &HostCheckCommand| {
        let mut parts = vec![c.program.as_str()];
        parts.extend(c.args.iter().map(String::as_str));
        parts.join(" ")
    };
    let sandboxed_cmds: Vec<String> = sandboxed.iter().map(cmd_str).collect();
    let skipped_cmds: Vec<(String, &str)> = skipped.iter().map(|(c, r)| (cmd_str(c), *r)).collect();

    for expected in &expected_from_workflows {
        let in_sandboxed = sandboxed_cmds.contains(expected);
        let skip_entry = skipped_cmds.iter().find(|(c, _)| c == expected);
        match (in_sandboxed, skip_entry) {
            (true, Some(_)) => {
                return Err(format!(
                    "workflow check command appears in both sandboxed and skipped lists: {expected:?}"
                ));
            }
            (false, None) => {
                return Err(format!(
                    "workflow check command missing from sandboxed subset and skip list: {expected:?}"
                ));
            }
            (false, Some((_, reason))) if reason.trim().is_empty() => {
                return Err(format!(
                    "skipped workflow check command {expected:?} has empty skip reason"
                ));
            }
            _ => {}
        }
    }
    for code in &sandboxed_cmds {
        if !expected_from_workflows.contains(code) {
            return Err(format!(
                "sandboxed host check not in .github/workflows: {code:?} (workflows have {expected_from_workflows:?})"
            ));
        }
    }
    for (code, _) in &skipped_cmds {
        if !expected_from_workflows.contains(code) {
            return Err(format!(
                "skipped host check not in .github/workflows: {code:?} (workflows have {expected_from_workflows:?})"
            ));
        }
    }
    Ok(())
}

#[test]
fn ci_aligned_host_checks_match_github_workflows() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let check_yml = std::fs::read_to_string(root.join(".github/workflows/check.yml")).unwrap();
    let privacy_yml =
        std::fs::read_to_string(root.join(".github/workflows/privacy-scan.yml")).unwrap();
    let ui_pkg: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(root.join("apps/polyclave-app/ui/package.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(
        ui_pkg["scripts"]["typecheck"].as_str(),
        Some("tsc --noEmit"),
        "UI typecheck script must stay tsc --noEmit"
    );

    let full_checks = ci_aligned_host_checks();

    // RealHostCheckRunner::ci_aligned() with all prerequisites present runs exactly the
    // sandboxed subset and records every other CI check as skipped ("left to the host gate and CI").
    let full_wt = tempfile::tempdir().unwrap();
    std::fs::write(full_wt.path().join("Cargo.toml"), "[workspace]\n").unwrap();
    std::fs::create_dir_all(full_wt.path().join("apps/polyclave-app/ui")).unwrap();
    std::fs::write(
        full_wt.path().join("apps/polyclave-app/ui/package.json"),
        "{}",
    )
    .unwrap();
    std::fs::create_dir_all(full_wt.path().join("scripts")).unwrap();
    std::fs::write(
        full_wt.path().join("scripts/privacy-scan.sh"),
        "#!/bin/sh\n",
    )
    .unwrap();

    let runner = RealHostCheckRunner::ci_aligned();
    let rust_only = runner.commands_for_range(&["crates/polyclave-hub/src/pr_gate.rs".into()]);
    assert_eq!(rust_only, full_checks);
    let with_ui =
        runner.commands_for_range(&["apps/polyclave-app/ui/src/views/inspector.ts".into()]);
    assert_eq!(with_ui, full_checks);

    let mut runner_sandboxed = Vec::new();
    let mut runner_skipped = Vec::new();
    for cmd in runner.commands_for_range(&[]) {
        match runner.skip_reason_for_check(full_wt.path(), &cmd) {
            None => runner_sandboxed.push(cmd),
            Some(reason) => runner_skipped.push((cmd, reason)),
        }
    }
    let skipped_refs: Vec<(HostCheckCommand, &str)> = runner_skipped
        .iter()
        .map(|(cmd, reason)| (cmd.clone(), reason.as_str()))
        .collect();
    compare_workflow_and_host_checks(&check_yml, &privacy_yml, &runner_sandboxed, &skipped_refs)
        .unwrap();
    for (_, got_reason) in &runner_skipped {
        assert_eq!(got_reason, LEFT_TO_HOST_GATE_AND_CI_REASON);
    }

    // Mutation test: adding an extra command inside a multi-line `run: |` block fails comparison
    // unless that step is in the sandboxed subset or the skip list.
    let mutated = check_yml.replacen(
        "git diff --exit-code -- apps/polyclave-app/ui/src/generated/proto.ts",
        "git diff --exit-code -- apps/polyclave-app/ui/src/generated/proto.ts\n          cargo test --locked -p polyclave-core --smoke-extra",
        1,
    );
    assert_ne!(mutated, check_yml);
    let drift =
        compare_workflow_and_host_checks(&mutated, &privacy_yml, &runner_sandboxed, &skipped_refs)
            .unwrap_err();
    assert!(
        drift.contains("cargo test --locked -p polyclave-core --smoke-extra"),
        "{drift}"
    );

    // Mutation tests: only the exact Chrome updater removal is preparation, and
    // nothing else may join its step.
    let extra = "rm -rf extra-target";
    for (replacement, reported) in [
        (
            REMOVE_CHROME_UPDATER.replace("GoogleUpdater.app", "Other.app"),
            "Other.app",
        ),
        (
            format!("{REMOVE_CHROME_UPDATER} extra-target"),
            "extra-target",
        ),
        (format!("{REMOVE_CHROME_UPDATER} && {extra}"), extra),
        (
            format!("|\n          {REMOVE_CHROME_UPDATER}\n          {extra}"),
            extra,
        ),
    ] {
        let mutated = check_yml.replacen(REMOVE_CHROME_UPDATER, &replacement, 1);
        assert_ne!(mutated, check_yml);
        let drift = compare_workflow_and_host_checks(
            &mutated,
            &privacy_yml,
            &runner_sandboxed,
            &skipped_refs,
        )
        .unwrap_err();
        assert!(drift.contains(reported), "{drift}");
    }

    // Mutation tests: a named test step without its guard fails comparison.
    for (mutated, reason) in [
        (
            check_yml.replacen(NAMED_TEST_GUARD, "true", 1),
            "lost its guard",
        ),
        (check_yml.replacen(NAMED_TEST_TEE, "", 1), "has no guard"),
    ] {
        assert_ne!(mutated, check_yml);
        let drift = compare_workflow_and_host_checks(
            &mutated,
            &privacy_yml,
            &runner_sandboxed,
            &skipped_refs,
        )
        .unwrap_err();
        assert!(drift.contains(reason), "{drift}");
    }

    // Mutation test: the guard is not accepted on a command that names no test.
    let unnamed = "git diff --exit-code -- apps/polyclave-app/ui/src/generated/proto.ts";
    let mutated = check_yml.replacen(
        unnamed,
        &format!("{unnamed}{NAMED_TEST_TEE}\n          {NAMED_TEST_GUARD}"),
        1,
    );
    assert_ne!(mutated, check_yml);
    let drift =
        compare_workflow_and_host_checks(&mutated, &privacy_yml, &runner_sandboxed, &skipped_refs)
            .unwrap_err();
    assert!(drift.contains("names no test"), "{drift}");

    // Mutation tests: the split test jobs must stay complementary and unfiltered.
    // No newline in the needles: a Windows checkout may end lines with CRLF.
    let [rest, one, hub] = SPLIT_TEST_SET.map(|part| format!("- run: {part}"));
    for (part, replacement) in [
        (&rest, String::new()),
        (&one, String::new()),
        (&hub, String::new()),
        (&rest, rest.replace("polyclaved", "polyclave-hub")),
        (&one, one.replace("polyclaved", "polyclave-hub")),
        (&rest, rest.replace("polyclave-hub", "polyclaved")),
        (&hub, hub.replace("polyclave-hub", "polyclaved")),
        (&rest, rest.replace(" --exclude polyclave-hub", "")),
        (&rest, format!("{rest} some_filter")),
        (&one, format!("{one} some_filter")),
        (&hub, format!("{hub} some_filter")),
        (&rest, format!("{rest} --lib")),
        (&one, format!("{one} --lib")),
        (&hub, format!("{hub} --lib")),
        (&rest, format!("{rest}\n      {rest}")),
        (&one, format!("{one}\n      {one}")),
        (&hub, format!("{hub}\n      {hub}")),
    ] {
        let mutated = check_yml.replacen(part.as_str(), &replacement, 1);
        assert_ne!(mutated, check_yml);
        compare_workflow_and_host_checks(&mutated, &privacy_yml, &runner_sandboxed, &skipped_refs)
            .expect_err(&replacement);
    }
}
