//! Build script for `opplock-ui`: embeds `RT_MANIFEST` (`opplock.exe.manifest`),
//! `VS_VERSION_INFO` (`ProductName = "OppLock"`), and an application `.ico` into `opplock.exe`.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=resources/opplock.exe.manifest");
    println!("cargo:rerun-if-changed=build.rs");

    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));
    let manifest_path = manifest_dir.join("resources").join("opplock.exe.manifest");

    assert!(
        manifest_path.is_file(),
        "missing Win32 manifest at {}",
        manifest_path.display()
    );

    let pkg_version = env::var("CARGO_PKG_VERSION").unwrap_or_else(|_| "0.1.0".to_string());
    let (maj, min, pat) = parse_semver(&pkg_version);

    // 1. Generate a crisp 32x32 32-bit BGRA Windows .ico in OUT_DIR (zero external assets needed).
    let ico_path = out_dir.join("opplock.ico");
    write_icon_ico(&ico_path).expect("write opplock.ico");

    // 2. Write Win32 resource script (.rc) referencing RT_MANIFEST, IDI_ICON, and VS_VERSION_INFO.
    let rc_path = out_dir.join("opplock.rc");
    let res_path = out_dir.join("opplock.res");
    let manifest_rc = escape_rc_path(&manifest_path);
    let ico_rc = escape_rc_path(&ico_path);

    let rc_content = format!(
        r#"#pragma code_page(65001)

1 24 "{manifest_rc}"
1 ICON "{ico_rc}"

1 VERSIONINFO
FILEVERSION {maj},{min},{pat},0
PRODUCTVERSION {maj},{min},{pat},0
FILEFLAGSMASK 0x3fL
FILEFLAGS 0x0L
FILEOS 0x40004L
FILETYPE 0x1L
FILESUBTYPE 0x0L
BEGIN
    BLOCK "StringFileInfo"
    BEGIN
        BLOCK "040904B0"
        BEGIN
            VALUE "CompanyName", "OppLock Contributors\0"
            VALUE "FileDescription", "OppLock Virtual Force-Feedback Countersteer Engine\0"
            VALUE "FileVersion", "{maj}.{min}.{pat}.0\0"
            VALUE "InternalName", "opplock\0"
            VALUE "LegalCopyright", "Copyright (c) OppLock Contributors (MIT License)\0"
            VALUE "OriginalFilename", "opplock.exe\0"
            VALUE "ProductName", "OppLock\0"
            VALUE "ProductVersion", "{maj}.{min}.{pat}.0\0"
        END
    END
    BLOCK "VarFileInfo"
    BEGIN
        VALUE "Translation", 0x0409, 1200
    END
END
"#
    );
    fs::write(&rc_path, rc_content).expect("write opplock.rc");

    // 3. Compile .rc -> .res using Windows SDK rc.exe (preferred) or llvm-rc fallback.
    // If neither resource compiler is available (e.g. GNU toolchain without Windows SDK),
    // skip resource embedding so the binaries still build; MSVC releases embed them normally.
    let Some(rc_tool) = find_resource_compiler() else {
        println!(
            "cargo:warning=rc.exe/llvm-rc not found; skipping Win32 resources (icon/manifest)"
        );
        return;
    };
    let is_llvm = rc_tool
        .file_name()
        .and_then(|s| s.to_str())
        .is_some_and(|n| n.to_ascii_lowercase().contains("llvm-rc"));

    let mut cmd = Command::new(&rc_tool);
    if is_llvm {
        cmd.arg("/FO").arg(&res_path).arg(&rc_path);
    } else {
        cmd.arg("/nologo").arg("/fo").arg(&res_path).arg(&rc_path);
    }

    let output = cmd.output().expect("failed to invoke resource compiler");
    assert!(
        output.status.success(),
        "resource compiler `{}` failed (status {:?}):\nstdout: {}\nstderr: {}",
        rc_tool.display(),
        output.status.code(),
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );

    // 4. Link the compiled .res strictly into the `opplock` GUI binary (never test harnesses).
    println!("cargo:rustc-link-arg-bin=opplock={}", res_path.display());
}

fn parse_semver(ver: &str) -> (u16, u16, u16) {
    let mut parts = ver.split('.').map(|seg| {
        let digits: String = seg.chars().take_while(char::is_ascii_digit).collect();
        digits.parse::<u16>().unwrap_or(0)
    });
    (
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(1),
        parts.next().unwrap_or(0),
    )
}

fn escape_rc_path(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "\\\\")
}

fn find_resource_compiler() -> Option<PathBuf> {
    // Prefer rc.exe on PATH first.
    if let Some(p) = which("rc.exe") {
        return Some(p);
    }

    // Search standard Windows 10/11 SDK installations (newest SDK version first).
    let kits_bin = Path::new(r"C:\Program Files (x86)\Windows Kits\10\bin");
    if kits_bin.is_dir() {
        let mut versions: Vec<PathBuf> = fs::read_dir(kits_bin)
            .ok()?
            .filter_map(|e| e.ok().map(|entry| entry.path()))
            .filter(|p| p.is_dir())
            .collect();
        versions.sort();
        versions.reverse();

        for ver_dir in versions {
            for arch in ["x64", "x86"] {
                let candidate = ver_dir.join(arch).join("rc.exe");
                if candidate.is_file() {
                    return Some(candidate);
                }
            }
        }
    }

    which("llvm-rc.exe")
}

fn which(exe: &str) -> Option<PathBuf> {
    let path_var = env::var_os("PATH")?;
    for dir in env::split_paths(&path_var) {
        let candidate = dir.join(exe);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

/// Writes a valid 32x32 32-bit BGRA Windows `.ico` matching `OppLock`'s steering-lock emblem.
fn write_icon_ico(path: &Path) -> std::io::Result<()> {
    const W: usize = 32;
    const H: usize = 32;
    const PIXEL_BYTES: usize = W * H * 4;
    const MASK_ROW_BYTES: usize = 4; // 32 bits padded to 4-byte boundary
    const MASK_BYTES: usize = H * MASK_ROW_BYTES;
    const DIB_SIZE: u32 = 40 + PIXEL_BYTES as u32 + MASK_BYTES as u32;

    let mut out = Vec::with_capacity(6 + 16 + DIB_SIZE as usize);

    // ICONDIR header (6 bytes)
    out.extend_from_slice(&0u16.to_le_bytes()); // reserved
    out.extend_from_slice(&1u16.to_le_bytes()); // type = 1 (ICO)
    out.extend_from_slice(&1u16.to_le_bytes()); // count = 1

    // ICONDIRENTRY (16 bytes)
    out.push(W as u8);
    out.push(H as u8);
    out.push(0); // color count
    out.push(0); // reserved
    out.extend_from_slice(&1u16.to_le_bytes()); // planes
    out.extend_from_slice(&32u16.to_le_bytes()); // bit count
    out.extend_from_slice(&DIB_SIZE.to_le_bytes()); // bytes in resource
    out.extend_from_slice(&22u32.to_le_bytes()); // offset (6 + 16)

    // BITMAPINFOHEADER (40 bytes) — height is 2*H for XOR + AND masks
    out.extend_from_slice(&40u32.to_le_bytes());
    out.extend_from_slice(&(W as i32).to_le_bytes());
    out.extend_from_slice(&((H * 2) as i32).to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // planes
    out.extend_from_slice(&32u16.to_le_bytes()); // bpp
    out.extend_from_slice(&0u32.to_le_bytes()); // BI_RGB
    out.extend_from_slice(&((PIXEL_BYTES + MASK_BYTES) as u32).to_le_bytes());
    out.extend_from_slice(&0i32.to_le_bytes()); // x ppm
    out.extend_from_slice(&0i32.to_le_bytes()); // y ppm
    out.extend_from_slice(&0u32.to_le_bytes()); // clr used
    out.extend_from_slice(&0u32.to_le_bytes()); // clr important

    // Bottom-up 32-bit BGRA pixels
    let c = (W as f32 - 1.0) * 0.5;
    for y_inv in (0..H).rev() {
        for x in 0..W {
            let dx = x as f32 - c;
            let dy = y_inv as f32 - c;
            let dist = dx.hypot(dy);
            let mut rgba = [0u8, 0, 0, 0];

            if dist <= 15.0 {
                rgba = [5, 5, 6, 255];
                if dist >= 14.0 {
                    rgba = [42, 42, 48, 255];
                } else if dist <= 2.8 {
                    rgba = [34, 211, 238, 255];
                } else if (9.2..=12.2).contains(&dist) {
                    rgba = [245, 245, 247, 255];
                } else if dist < 9.5 {
                    let horiz = dy.abs() <= 1.3 && dx.abs() <= 9.2;
                    let vert = dx.abs() <= 1.3 && (0.0..=9.2).contains(&dy);
                    if horiz || vert {
                        rgba = [245, 245, 247, 255];
                    }
                }
            }

            // BGRA byte order for Windows DIB
            out.extend_from_slice(&[rgba[2], rgba[1], rgba[0], rgba[3]]);
        }
    }

    // AND mask (all zero — alpha channel controls transparency)
    out.resize(out.len() + MASK_BYTES, 0u8);

    fs::write(path, out)
}
