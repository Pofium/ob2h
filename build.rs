//! Сборка Windows-ресурсов (иконка `packaging/ob2h.ico` и версия) для `ob2h.exe`.
//! Ноль внешних build-зависимостей: использует штатный `rc.exe` (Windows SDK) или `windres`.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=packaging/ob2h.ico");

    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let manifest_dir = match env::var("CARGO_MANIFEST_DIR") {
        Ok(v) => PathBuf::from(v),
        Err(_) => return,
    };
    let ico_path = manifest_dir.join("packaging").join("ob2h.ico");
    if !ico_path.exists() {
        println!("cargo:warning=packaging/ob2h.ico не найден, иконка не встроена");
        return;
    }

    let out_dir = match env::var("OUT_DIR") {
        Ok(v) => PathBuf::from(v),
        Err(_) => return,
    };

    let ico_rc = ico_path.to_string_lossy().replace('\\', "/");
    let pkg_ver = env::var("CARGO_PKG_VERSION").unwrap_or_else(|_| "2.0.0".to_string());
    let parts: Vec<u16> = pkg_ver
        .split('.')
        .filter_map(|p| p.split('-').next()?.parse::<u16>().ok())
        .collect();
    let (maj, min, pat) = (
        *parts.first().unwrap_or(&2),
        *parts.get(1).unwrap_or(&0),
        *parts.get(2).unwrap_or(&0),
    );

    let rc_content = format!(
        r#"1 ICON "{ico_rc}"

1 VERSIONINFO
FILEVERSION {maj},{min},{pat},0
PRODUCTVERSION {maj},{min},{pat},0
FILEOS 0x40004L
FILETYPE 0x1L
BEGIN
    BLOCK "StringFileInfo"
    BEGIN
        BLOCK "040904B0"
        BEGIN
            VALUE "CompanyName", "OmnesProducts\0"
            VALUE "FileDescription", "ob2h — OmnesBot to Harness MCP Memory & Knowledge Graph\0"
            VALUE "FileVersion", "{pkg_ver}\0"
            VALUE "InternalName", "ob2h\0"
            VALUE "OriginalFilename", "ob2h.exe\0"
            VALUE "ProductName", "ob2h\0"
            VALUE "ProductVersion", "{pkg_ver}\0"
        END
    END
    BLOCK "VarFileInfo"
    BEGIN
        VALUE "Translation", 0x0409, 1200
    END
END
"#
    );

    let rc_path = out_dir.join("ob2h.rc");
    if let Err(e) = fs::write(&rc_path, rc_content) {
        println!("cargo:warning=Не удалось записать ob2h.rc: {e}");
        return;
    }

    let target_env = env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    if target_env == "msvc" {
        let Some(rc_exe) = find_msvc_rc() else {
            println!("cargo:warning=rc.exe (Windows SDK) не найден, иконка не встроена");
            return;
        };
        let res_path = out_dir.join("ob2h.res");
        let status = Command::new(&rc_exe)
            .args(["/nologo", "/fo"])
            .arg(&res_path)
            .arg(&rc_path)
            .status();
        match status {
            Ok(st) if st.success() => {
                println!("cargo:rustc-link-arg-bin=ob2h={}", res_path.display());
            }
            Ok(st) => {
                println!("cargo:warning=rc.exe завершился с кодом {:?}", st.code());
            }
            Err(e) => {
                println!("cargo:warning=Не удалось запустить rc.exe: {e}");
            }
        }
    } else if target_env == "gnu" {
        let windres = find_in_path("windres")
            .or_else(|| find_in_path("x86_64-w64-mingw32-windres"));
        let Some(windres) = windres else {
            println!("cargo:warning=windres не найден, иконка не встроена");
            return;
        };
        let obj_path = out_dir.join("ob2h_res.o");
        let status = Command::new(windres)
            .arg(&rc_path)
            .arg(&obj_path)
            .status();
        if let Ok(st) = status {
            if st.success() {
                println!("cargo:rustc-link-arg-bin=ob2h={}", obj_path.display());
            }
        }
    }
}

/// Поиск `rc.exe` в `PATH` или стандартных путях Windows Kits 10.
fn find_msvc_rc() -> Option<PathBuf> {
    if let Some(p) = find_in_path("rc.exe") {
        return Some(p);
    }
    let arch_dir = match env::var("CARGO_CFG_TARGET_ARCH").as_deref() {
        Ok("aarch64") => "arm64",
        Ok("x86") => "x86",
        _ => "x64",
    };
    let pf86 = env::var("ProgramFiles(x86)")
        .unwrap_or_else(|_| r"C:\Program Files (x86)".to_string());
    let kits_bin = Path::new(&pf86).join("Windows Kits").join("10").join("bin");
    let entries = fs::read_dir(&kits_bin).ok()?;
    let mut versions: Vec<PathBuf> = entries
        .filter_map(|e| e.ok())
        .map(|e| e.path().join(arch_dir).join("rc.exe"))
        .filter(|p| p.exists())
        .collect();
    versions.sort();
    versions.pop()
}

fn find_in_path(name: &str) -> Option<PathBuf> {
    let path_var = env::var_os("PATH")?;
    for dir in env::split_paths(&path_var) {
        let candidate = dir.join(name);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}
