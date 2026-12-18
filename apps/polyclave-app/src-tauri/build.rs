fn main() {
    #[cfg(any(target_os = "macos", windows))]
    {
        use std::{env, path::PathBuf};

        let manifest_dir =
            PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
        let out_dir = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR"));
        let mut config = read_tauri_config_override();

        if matches!(
            env::var("CARGO_CFG_TARGET_OS").as_deref(),
            Ok("macos" | "windows")
        ) {
            configure_desktop(&mut config);
        }

        let icons = make_icon(&out_dir);
        apply_icon_config(&mut config, &icons);
        apply_tauri_config_override(&config);

        let work_crate = prepare_tauri_build_workdir(&manifest_dir, &out_dir);
        env::set_current_dir(&work_crate).expect("enter tauri build workdir");
        let build_result = tauri_build::try_build(
            tauri_build::Attributes::new().config_path(manifest_dir.join("tauri.conf.json")),
        );
        env::set_current_dir(&manifest_dir).expect("restore manifest dir");
        if let Err(error) = build_result {
            panic!("failed to run tauri-build: {error:#}");
        }
    }
}

#[cfg(any(target_os = "macos", windows))]
fn read_tauri_config_override() -> Option<serde_json::Value> {
    match std::env::var("TAURI_CONFIG") {
        Ok(raw) => Some(serde_json::from_str(&raw).expect("TAURI_CONFIG must contain valid JSON")),
        Err(std::env::VarError::NotPresent) => None,
        Err(std::env::VarError::NotUnicode(_)) => panic!("TAURI_CONFIG must be valid UTF-8"),
    }
}

#[cfg(any(target_os = "macos", windows))]
fn configure_desktop(config: &mut Option<serde_json::Value>) {
    use std::{env, path::Path, process::Command};

    // This is the same production switch used by generate_context! (Tauri's
    // custom-protocol feature), not PROFILE: cargo check/test can be optimized.
    if !tauri_build::is_dev() {
        println!("cargo:rerun-if-changed=verify-frontend.mjs");
        println!("cargo:rerun-if-env-changed=TAURI_ENV_TARGET_TRIPLE");
        let status = Command::new("node")
            .arg("verify-frontend.mjs")
            .status()
            .expect("desktop packaging needs Node.js for frontendDist verification");
        assert!(
            status.success(),
            "invalid desktop frontendDist; run npm run build in the UI and verify the Tauri override"
        );
        return;
    }

    // Ordinary Rust development and tests must not depend on Node or a UI build.
    if env::var("PROFILE").as_deref() == Ok("release") {
        println!("cargo:warning=Development only: package with cargo tauri build (tauri/custom-protocol)");
    }
    println!("cargo:rerun-if-changed=../ui/dist");
    if !Path::new("../ui/dist/index.html").is_file() && config.is_none() {
        println!(
            "cargo:warning=Development shell only: run npm run build in ../ui for the desktop UI"
        );
        *config = Some(serde_json::json!({
            "build": { "frontendDist": "../ui-shell" }
        }));
    }
}

#[cfg(any(target_os = "macos", windows))]
fn make_icon(out_dir: &std::path::Path) -> [String; 2] {
    use std::fs;

    let dir = out_dir.join("icons");
    fs::create_dir_all(&dir).expect("icon directory");
    let mut image = vec![0; 32 * 32 * 4];
    let colors = [
        [248, 105, 117],
        [255, 173, 111],
        [252, 218, 139],
        [128, 216, 181],
        [107, 188, 244],
        [145, 145, 245],
        [204, 145, 243],
    ];
    for y in 2_i32..29 {
        for x in 2_i32..30 {
            let dx = x - 16;
            let dy = y - 16;
            let d = dx.abs() * 2 + dy.abs();
            if d < 14 {
                let rgb = if d < 10 {
                    [245, 247, 252]
                } else {
                    let sector = (((dy as f32).atan2(dx as f32) + std::f32::consts::PI)
                        / std::f32::consts::TAU
                        * 7.0)
                        .floor() as usize;
                    colors[sector.min(6)]
                };
                let index = (y as usize * 32 + x as usize) * 4;
                image[index..index + 3].copy_from_slice(&rgb);
                image[index + 3] = 255;
            }
        }
    }
    let mut bytes = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut bytes, 32, 32);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder
            .write_header()
            .expect("icon header")
            .write_image_data(&image)
            .expect("icon pixels");
    }
    let png_path = dir.join("icon.png");
    write_if_changed(&png_path, &bytes, "PNG icon");

    let mut ico = vec![0, 0, 1, 0, 1, 0, 32, 32, 0, 0, 1, 0, 32, 0];
    ico.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
    ico.extend_from_slice(&22_u32.to_le_bytes());
    ico.extend_from_slice(&bytes);
    let ico_path = dir.join("icon.ico");
    write_if_changed(&ico_path, &ico, "ICO icon");

    [
        png_path.to_str().expect("UTF-8 OUT_DIR").to_owned(),
        ico_path.to_str().expect("UTF-8 OUT_DIR").to_owned(),
    ]
}

#[cfg(any(target_os = "macos", windows))]
fn apply_icon_config(config: &mut Option<serde_json::Value>, icons: &[String; 2]) {
    let root = config
        .get_or_insert_with(|| serde_json::Value::Object(serde_json::Map::new()))
        .as_object_mut()
        .expect("TAURI_CONFIG must be a JSON object");
    let bundle = root
        .entry("bundle")
        .or_insert_with(|| serde_json::Value::Object(serde_json::Map::new()))
        .as_object_mut()
        .expect("TAURI_CONFIG.bundle must be a JSON object");
    bundle
        .entry("icon")
        .or_insert_with(|| serde_json::json!(icons));
}

#[cfg(any(target_os = "macos", windows))]
fn apply_tauri_config_override(config: &Option<serde_json::Value>) {
    if let Some(value) = config {
        let serialized = serde_json::to_string(value).expect("serialize TAURI_CONFIG");
        std::env::set_var("TAURI_CONFIG", &serialized);
        println!("cargo:rustc-env=TAURI_CONFIG={serialized}");
    }
}

#[cfg(any(target_os = "macos", windows))]
fn prepare_tauri_build_workdir(
    manifest_dir: &std::path::Path,
    out_dir: &std::path::Path,
) -> std::path::PathBuf {
    use std::fs;

    let work_root = out_dir.join("tauri-build");
    let workspace_root = manifest_dir
        .ancestors()
        .skip(1)
        .find(|dir| dir.join("Cargo.toml").is_file());
    let work_crate = if let Some(ws_root) = workspace_root {
        let rel = manifest_dir
            .strip_prefix(ws_root)
            .expect("manifest dir inside workspace root");
        let work_crate = work_root.join(rel);
        fs::create_dir_all(&work_crate).expect("tauri build workdir");
        let ws_toml = fs::read(ws_root.join("Cargo.toml")).expect("read workspace Cargo.toml");
        write_if_changed(
            &work_root.join("Cargo.toml"),
            &ws_toml,
            "workspace Cargo.toml",
        );
        work_crate
    } else {
        fs::create_dir_all(&work_root).expect("tauri build workdir");
        work_root
    };
    let crate_toml = fs::read(manifest_dir.join("Cargo.toml")).expect("read crate Cargo.toml");
    write_if_changed(
        &work_crate.join("Cargo.toml"),
        &crate_toml,
        "crate Cargo.toml",
    );
    work_crate
}

#[cfg(any(target_os = "macos", windows))]
fn write_if_changed(path: &std::path::Path, bytes: &[u8], label: &str) {
    if std::fs::read(path).ok().as_deref() != Some(bytes) {
        std::fs::write(path, bytes).expect(label);
    }
}
