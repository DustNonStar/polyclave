fn main() {
    #[cfg(any(target_os = "macos", windows))]
    {
        if matches!(
            std::env::var("CARGO_CFG_TARGET_OS").as_deref(),
            Ok("macos" | "windows")
        ) {
            configure_desktop();
        }
        make_icon();
        tauri_build::build();
    }
}

#[cfg(any(target_os = "macos", windows))]
fn configure_desktop() {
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
    if !Path::new("../ui/dist/index.html").is_file() && env::var_os("TAURI_CONFIG").is_none() {
        println!(
            "cargo:warning=Development shell only: run npm run build in ../ui for the desktop UI"
        );
        let config = r#"{"build":{"frontendDist":"../ui-shell"}}"#;
        env::set_var("TAURI_CONFIG", config);
        println!("cargo:rustc-env=TAURI_CONFIG={config}");
    }
}

#[cfg(any(target_os = "macos", windows))]
fn make_icon() {
    use std::fs;
    use std::path::Path;
    let dir = Path::new("icons");
    fs::create_dir_all(dir).expect("icon directory");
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
    fs::write(dir.join("icon.png"), &bytes).expect("PNG icon");
    let mut ico = vec![0, 0, 1, 0, 1, 0, 32, 32, 0, 0, 1, 0, 32, 0];
    ico.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
    ico.extend_from_slice(&22_u32.to_le_bytes());
    ico.extend_from_slice(&bytes);
    fs::write(dir.join("icon.ico"), ico).expect("ICO icon");
}
