use std::{env, fmt::Write, fs, path::PathBuf, process::Command};

fn main() {
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR"));
    compile_icons(out.join("toolbar_icons.rs"));
    println!("cargo:rerun-if-changed=assets/icon.ico");
    println!("cargo:rerun-if-changed=assets/icon.rc");
    if env::var("CARGO_CFG_TARGET_OS").ok().as_deref() != Some("windows") {
        return;
    }
    let resource = out.join("speeching-icon.res");
    let rc = env::var_os("RC")
        .map(PathBuf::from)
        .or_else(find_windows_rc)
        .expect("Windows resource compiler not found; install the Windows SDK or set RC");
    let status = Command::new(rc)
        .arg("/nologo")
        .arg(format!("/fo{}", resource.display()))
        .arg("assets/icon.rc")
        .status()
        .expect("Failed to start the Windows resource compiler");
    assert!(status.success(), "Failed to compile the application icon");
    println!("cargo:rustc-link-arg={}", resource.display());
}

// The toolbar uses centered SVG polylines. Compile them to egui coordinates so
// the glyphs scale with the window and use the current theme.
fn compile_icons(out: PathBuf) {
    let mut source = String::new();
    for (name, file) in [
        ("PROFILE_COPY", "profile-copy.svg"),
        ("PENCIL", "pencil.svg"),
        ("TRASH", "trash.svg"),
        ("CHECK", "check.svg"),
        ("CLOSE", "close.svg"),
        ("PROFILES", "instruction-profiles.svg"),
        ("PIN", "pin.svg"),
        ("HUD_MICROPHONE", "hud-microphone.svg"),
        ("HUD_MICROPHONE_OFF", "hud-microphone-off.svg"),
        ("SCREEN_SHARE", "screen-share.svg"),
    ] {
        let path = format!("assets/icons/{file}");
        println!("cargo:rerun-if-changed={path}");
        let svg = fs::read_to_string(&path).unwrap_or_else(|error| panic!("{path}: {error}"));
        writeln!(source, "pub const {name}: &[&[(f32, f32)]] = &[").unwrap();
        let mut paths = 0;
        for points in svg.split("<polyline points=\"").skip(1) {
            let (points, _) = points.split_once('"').expect("Unterminated SVG polyline");
            let pairs: Vec<(f32, f32)> = points
                .split_ascii_whitespace()
                .map(|pair| {
                    let (x, y) = pair
                        .split_once(',')
                        .expect("Expected an SVG coordinate pair");
                    (
                        x.parse().expect("Invalid SVG x coordinate"),
                        y.parse().expect("Invalid SVG y coordinate"),
                    )
                })
                .collect();
            assert!(pairs.len() >= 2, "Expected a line in {path}");
            writeln!(source, "    &{pairs:?},").unwrap();
            paths += 1;
        }
        assert!(paths > 0, "No SVG polylines in {path}");
        source.push_str("];\n");
    }
    fs::write(out, source).expect("Could not write toolbar icon coordinates");
}

fn find_windows_rc() -> Option<PathBuf> {
    let base = PathBuf::from(env::var_os("ProgramFiles(x86)")?).join("Windows Kits/10/bin");
    let mut versions: Vec<_> = std::fs::read_dir(base)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .collect();
    versions.sort();
    versions
        .into_iter()
        .rev()
        .map(|p| p.join("x64/rc.exe"))
        .find(|p| p.is_file())
}
