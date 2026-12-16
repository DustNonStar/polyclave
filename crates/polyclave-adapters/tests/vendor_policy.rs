//! Native Seatbelt tests must not inherit a developer's login, proxy or custom home.
#![cfg(target_os = "macos")]

use polyclave_adapters::{prepare_isolated_home, MacosSeatbeltIsolation, WorkerIsolation};
use polyclave_proto::Vendor;
use std::{fs, path::Path, process::Command};

const SOURCES: [(Vendor, &str, &str, &str); 4] = [
    (Vendor::Codex, "CODEX_HOME", ".codex", "auth.json"),
    (
        Vendor::Claude,
        "CLAUDE_CONFIG_DIR",
        ".claude",
        ".credentials.json",
    ),
    (Vendor::Agy, "AGY_HOME", ".gemini", "oauth_creds.json"),
    (Vendor::Dsh, "DSH_HOME", ".dsh", ".credentials.yaml"),
];

#[test]
fn custom_sources_match_launch_and_deny_non_login_material() {
    let Some(root) = std::env::var_os("POLYCLAVE_SYNTHETIC_ROOT") else {
        let temp = tempfile::tempdir().unwrap();
        let root = polyclave_os::canonical_real_path(temp.path())
            .unwrap()
            .join("fixture");
        let mut child = Command::new(std::env::current_exe().unwrap());
        child
            .env_clear()
            .env("POLYCLAVE_SYNTHETIC_ROOT", &root)
            .env("HOME", root.join("home"))
            .env("POLYCLAVE_NO_KEYCHAIN", "1")
            .env("GEMINI_HOME", root.join("alternate"))
            .args([
                "--exact",
                "custom_sources_match_launch_and_deny_non_login_material",
                "--nocapture",
            ]);
        for (_, var, _, _) in SOURCES {
            child.env(var, root.join(var));
        }
        assert!(child.status().unwrap().success());
        return;
    };
    let root = Path::new(&root);
    fs::create_dir(root).unwrap();
    let home = root.join("home");
    let state = root.join("state");
    let work = root.join("work");
    let stage = root.join("stage");
    let scratch = state.join("tmp/worker-5");
    for path in [&home, &work, &stage, &scratch, &root.join("alternate")] {
        fs::create_dir_all(path).unwrap();
    }
    // Detection precedes configuration creation; a link may change its target
    // before a later launch. Neither default nor lower-priority roots disappear.
    let iso = MacosSeatbeltIsolation::detect(&state).unwrap();
    let mut blocked = vec![root.join("alternate/private")];
    for (_, var, default, login) in SOURCES {
        let actual = root.join(format!("configured {var}"));
        fs::create_dir(&actual).unwrap();
        std::os::unix::fs::symlink(&actual, root.join(var)).unwrap();
        fs::write(actual.join(login), var).unwrap();
        blocked.push(home.join(default).join(login));
        blocked.push(actual.join("settings.json"));
    }
    for name in [
        ".claude.json",
        ".cargo/credentials.toml",
        ".config/git/credentials",
        ".docker/config.json",
    ] {
        blocked.push(home.join(name));
    }
    for path in &blocked {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, "unrelated synthetic setting").unwrap();
    }
    for (vendor, var, _, login) in SOURCES {
        let own = prepare_isolated_home(&state, vendor).unwrap();
        assert_eq!(fs::read_to_string(own.join(login)).unwrap(), var);
        assert!(
            !own.join("settings.json").exists(),
            "management configuration was provisioned"
        );
        let mut roots = vec![work.clone(), stage.clone()];
        if vendor != Vendor::Claude {
            roots.push(scratch.clone());
        }
        let (sandbox, args) = iso
            .verified_worker_command_for(
                vendor,
                Path::new("/bin/cat"),
                &[],
                &roots,
                None,
                "http://127.0.0.1:4310/mcp",
            )
            .unwrap();
        let profile = args[1].to_str().unwrap();
        for (_, key, default, _) in SOURCES {
            for path in [root.join(format!("configured {key}")), home.join(default)] {
                assert!(
                    profile.contains(&format!("(subpath \"{}\")", path.display())),
                    "missing root {path:?}"
                );
            }
        }
        assert!(profile.contains("com.apple.pasteboard.1"));
        assert!(profile.contains(&format!(
            "(literal \"{}\")",
            root.join(format!("configured {var}")).join(login).display()
        )));
        let other_logins = SOURCES
            .iter()
            .filter(|(v, ..)| *v != vendor)
            .map(|(_, key, _, name)| root.join(key).join(name));
        let denied = blocked
            .iter()
            .cloned()
            .chain(other_logins)
            .collect::<Vec<_>>();
        // Check the resolved login target here. The Claude launcher fixture
        // separately reads it through its fresh turn-specific projection.
        let target = polyclave_os::canonical_real_path(&own.join(login)).unwrap();
        check_reads(&sandbox, &args, &target, var, &denied);
    }
    // A non-resolving source must not silently drop its denials.
    fs::remove_file(root.join("AGY_HOME")).unwrap();
    std::os::unix::fs::symlink("missing", root.join("AGY_HOME")).unwrap();
    assert!(iso.build_profile(&[work]).is_err());
}

fn check_reads(
    sandbox: &Path,
    args: &[std::ffi::OsString],
    login: &Path,
    marker: &str,
    denied: &[std::path::PathBuf],
) {
    let probe = |path: &Path| Command::new(sandbox).args(args).arg(path).output().unwrap();
    let login_read = probe(login);
    assert!(login_read.status.success());
    assert_eq!(login_read.stdout, marker.as_bytes());
    for path in denied {
        assert!(path.is_file());
        assert!(!probe(path).status.success(), "unrelated read: {path:?}");
    }
}
