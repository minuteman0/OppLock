//! Automated Security & Packaging Hygiene Audit for `OppLock`.
//!
//! Enforces workspace-wide architectural, least-privilege, and packaging invariants.

#![forbid(unsafe_code)]

use std::fs;
use std::path::{Path, PathBuf};

use opplock_engine::opplock_win::DriverManifest;

fn workspace_root() -> PathBuf {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    manifest_dir
        .parent()
        .and_then(Path::parent)
        .expect("opplock workspace root")
        .to_path_buf()
}

fn collect_files(dir: &Path, exts: &[&str], out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if matches!(name, "target" | ".git" | "dist" | "cache") {
                continue;
            }
            collect_files(&path, exts, out);
        } else if path.is_file() {
            let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
            if exts.is_empty() || exts.iter().any(|wanted| ext.eq_ignore_ascii_case(wanted)) {
                out.push(path);
            }
        }
    }
}

#[test]
fn safe_crates_enforce_forbid_unsafe_code() {
    let root = workspace_root();
    let required_forbid_files = [
        "crates/opplock-core/src/lib.rs",
        "crates/opplock-engine/src/lib.rs",
        "crates/opplock-engine/src/bin/opplock-cli.rs",
        "crates/opplock-ui/src/lib.rs",
        "crates/opplock-ui/src/main.rs",
    ];

    for rel in required_forbid_files {
        let path = root.join(rel);
        let content = fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("failed to read {}: {e}", path.display()));
        assert!(
            content.contains("#![forbid(unsafe_code)]"),
            "{rel} must contain #![forbid(unsafe_code)]"
        );
    }
}

#[test]
fn runtime_src_contains_zero_subprocess_spawns() {
    let root = workspace_root();
    let crate_src_dirs = [
        root.join("crates/opplock-core/src"),
        root.join("crates/opplock-win/src"),
        root.join("crates/opplock-engine/src"),
        root.join("crates/opplock-ui/src"),
    ];

    let forbidden_tokens = [
        "std::process::Command",
        "process::Command::new",
        "Command::new(",
        "HidHideCLI.exe",
        "pnputil.exe",
        "powershell.exe",
        "cmd.exe",
    ];

    let mut files = Vec::new();
    for dir in &crate_src_dirs {
        collect_files(dir, &["rs"], &mut files);
    }
    assert!(
        !files.is_empty(),
        "expected runtime source files under crates/*/src"
    );

    for path in files {
        let content = fs::read_to_string(&path).expect("read runtime .rs file");
        for (idx, line) in content.lines().enumerate() {
            let trimmed = line.trim();
            if trimmed.starts_with("//") {
                continue;
            }
            for token in forbidden_tokens {
                assert!(
                    !trimmed.contains(token),
                    "forbidden runtime subprocess token `{token}` found at {}:{}: {trimmed}",
                    path.display(),
                    idx + 1
                );
            }
        }
    }
}

#[test]
fn crate_dependency_dag_and_release_unwind_are_strictly_preserved() {
    let root = workspace_root();

    let root_toml = fs::read_to_string(root.join("Cargo.toml")).expect("read root Cargo.toml");
    assert!(
        root_toml.contains(r#"panic = "unwind""#),
        "root Cargo.toml must keep panic = \"unwind\" in [profile.release]"
    );

    let core_toml = fs::read_to_string(root.join("crates/opplock-core/Cargo.toml"))
        .expect("read opplock-core Cargo.toml");
    for forbidden in ["windows", "opplock-win", "vigem-client", "hidapi", "eframe"] {
        assert!(
            !core_toml.contains(forbidden),
            "opplock-core must not depend on `{forbidden}`"
        );
    }

    let ui_toml = fs::read_to_string(root.join("crates/opplock-ui/Cargo.toml"))
        .expect("read opplock-ui Cargo.toml");
    for forbidden in ["opplock-win", "windows", "vigem-client", "hidapi"] {
        assert!(
            !ui_toml.contains(forbidden),
            "opplock-ui must not directly depend on `{forbidden}`"
        );
    }
}

#[test]
fn win32_manifest_and_build_script_satisfy_least_privilege_invariants() {
    let root = workspace_root();
    let manifest_path = root.join("crates/opplock-ui/resources/opplock.exe.manifest");
    let manifest = fs::read_to_string(&manifest_path).expect("read opplock.exe.manifest");

    assert!(
        manifest.contains(r#"level="asInvoker""#),
        "manifest must declare requestedExecutionLevel asInvoker"
    );
    assert!(
        !manifest.contains("requireAdministrator"),
        "everyday launch manifest must never requireAdministrator"
    );
    assert!(
        manifest.contains("PerMonitorV2"),
        "manifest must declare PerMonitorV2 DPI awareness"
    );
    assert!(
        manifest.contains("<longPathAware") && manifest.contains(">true</longPathAware>"),
        "manifest must declare longPathAware=true"
    );
    assert!(
        manifest.contains("{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}"),
        "manifest must declare Windows 10/11 compatibility GUID"
    );

    let build_rs = fs::read_to_string(root.join("crates/opplock-ui/build.rs"))
        .expect("read opplock-ui/build.rs");
    assert!(
        build_rs.contains(r#"VALUE "ProductName", "OppLock\0""#),
        "build.rs must embed ProductName = \"OppLock\""
    );
    assert!(
        build_rs.contains("cargo:rustc-link-arg-bin=opplock="),
        "build.rs must link compiled .res into the opplock binary"
    );
}

#[test]
fn driver_manifest_and_nsis_installer_satisfy_packaging_invariants() {
    let root = workspace_root();

    let json_raw = fs::read_to_string(root.join("installer/drivers-manifest.json"))
        .expect("read installer/drivers-manifest.json");
    let manifest = DriverManifest::from_json_str(&json_raw)
        .expect("drivers-manifest.json must parse and validate cleanly");

    assert_eq!(manifest.vigembus.version, "1.22.0");
    assert!(
        manifest
            .vigembus
            .url
            .starts_with("https://github.com/nefarius/ViGEmBus/")
    );
    assert!(manifest.vigembus.silent_args.iter().any(|a| a == "/qn"));
    assert!(
        manifest
            .vigembus
            .silent_args
            .iter()
            .any(|a| a == "/norestart")
    );

    assert_eq!(manifest.hidhide.version, "1.5.230");
    assert!(
        manifest
            .hidhide
            .url
            .starts_with("https://github.com/nefarius/HidHide/")
    );
    assert!(manifest.hidhide.silent_args.iter().any(|a| a == "/quiet"));
    assert!(
        manifest
            .hidhide
            .silent_args
            .iter()
            .any(|a| a == "/norestart")
    );

    let nsi =
        fs::read_to_string(root.join("installer/OppLock.nsi")).expect("read installer/OppLock.nsi");
    assert!(nsi.contains("RequestExecutionLevel admin"));
    assert!(nsi.contains(r#"InstallDir "$PROGRAMFILES64\${APP_NAME}""#));
    assert!(nsi.contains("/qn /norestart"));
    assert!(nsi.contains("/quiet /norestart"));
    assert!(
        !nsi.contains("RMDir /r \"$APPDATA") && !nsi.contains("Delete \"$APPDATA"),
        "NSIS uninstaller must strictly preserve %APPDATA%\\OppLock\\settings.json"
    );

    let build_ps1 = fs::read_to_string(root.join("scripts/build-release.ps1"))
        .expect("read scripts/build-release.ps1");
    assert!(build_ps1.contains("SHA256SUMS.txt"));
    assert!(build_ps1.contains("asInvoker"));

    let ci_yml = fs::read_to_string(root.join(".github/workflows/ci.yml"))
        .expect("read .github/workflows/ci.yml");
    assert!(ci_yml.contains("cargo fmt --check"));
    assert!(ci_yml.contains("cargo clippy --workspace --all-targets -- -D warnings"));
    assert!(ci_yml.contains("cargo test --workspace"));
    assert!(ci_yml.contains("build-release.ps1"));
}
