#[path = "src/icon.rs"]
mod icon;
use std::{
    env, fs, io,
    path::{Path, PathBuf},
    process::Command,
};

fn write_icon(out: &Path) -> io::Result<()> {
    let sizes = [16, 24, 32, 48, 64, 128];
    let mut ico = vec![0, 0, 1, 0, sizes.len() as u8, 0];
    let mut data = Vec::new();
    for size in sizes {
        let start = data.len();
        let mask_stride = ((size + 31) / 32 * 4) as usize;
        let mut mask = vec![0u8; mask_stride * size as usize];
        let rgba = icon::rgba(size);
        for n in [
            40i32,
            size,
            2 * size,
            0x200001,
            0,
            size * size * 4,
            0,
            0,
            0,
            0,
        ] {
            data.extend(n.to_le_bytes());
        }
        for (y, row) in rgba.chunks_exact(4 * size as usize).rev().enumerate() {
            for (x, pixel) in row.as_chunks::<4>().0.iter().enumerate() {
                data.extend([pixel[2], pixel[1], pixel[0], pixel[3]]);
                if pixel[3] == 0 {
                    mask[y * mask_stride + x / 8] |= 128 >> (x % 8);
                }
            }
        }
        data.extend(mask);
        ico.extend([size as u8, size as u8, 0, 0, 1, 0, 32, 0]);
        ico.extend(((data.len() - start) as u32).to_le_bytes());
        ico.extend(((6 + 16 * sizes.len() + start) as u32).to_le_bytes());
    }
    ico.extend(data);
    fs::write(out.join("music.ico"), ico)
}

fn find_rc() -> Option<PathBuf> {
    if let Some(rc) = env::var_os("RC") {
        return Some(rc.into());
    }
    if let Some(path) = env::var_os("PATH").and_then(|path| {
        env::split_paths(&path)
            .map(|p| p.join("rc.exe"))
            .find(|p| p.is_file())
    }) {
        return Some(path);
    }
    let root = PathBuf::from(env::var_os("ProgramFiles(x86)")?).join("Windows Kits/10/bin");
    root.read_dir()
        .ok()?
        .flatten()
        .map(|d| d.path().join("x64/rc.exe"))
        .filter(|p| p.is_file())
        .max()
}

fn run(cmd: &mut Command) {
    let status = cmd.status().unwrap_or_else(|e| panic!("{cmd:?}: {e}"));
    assert!(status.success(), "{cmd:?} returned {status}");
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=src/icon.rs");
    println!("cargo:rerun-if-changed=Cargo.toml");
    println!("cargo:rerun-if-env-changed=RC");
    println!("cargo:rerun-if-env-changed=WINDRES");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    write_icon(&out).unwrap();
    let version = env!("CARGO_PKG_VERSION");
    let numbers = version.replace('.', ",");
    let desc = env!("CARGO_PKG_DESCRIPTION");
    let script = format!(
        r#"#pragma code_page(65001)
LANGUAGE 25,1
1 ICON "music.ico"
1 VERSIONINFO
FILEVERSION {numbers},0
PRODUCTVERSION {numbers},0
FILEFLAGSMASK 0x3fL
FILEFLAGS 0
FILEOS 0x40004L
FILETYPE 1
BEGIN
    BLOCK "StringFileInfo"
    BEGIN
        BLOCK "041904B0"
        BEGIN
            VALUE "ProductName", "Yandex music downloader\0"
            VALUE "FileDescription", "{desc}\0"
            VALUE "Comments", "Скачивание всей коллекции или выбранных треков с отображением прогресса.\0"
            VALUE "InternalName", "Yandex music downloader\0"
            VALUE "OriginalFilename", "Yandex music downloader.exe\0"
            VALUE "ProductVersion", "{version}\0"
            VALUE "FileVersion", "{version}\0"
        END
    END
    BLOCK "VarFileInfo"
    BEGIN
        VALUE "Translation", 0x0419, 1200
    END
END
"#
    );
    fs::write(out.join("music.rc"), script).unwrap();
    let rc = find_rc();
    if let Some(ref tool) = rc {
        run(Command::new(tool).current_dir(&out).args([
            "/nologo",
            "/c65001",
            "/fo",
            "music.res",
            "music.rc",
        ]));
    }
    let resource = if env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        assert!(rc.is_some(), "Windows SDK rc.exe required");
        "music.res"
    } else {
        let windres = env::var_os("WINDRES").unwrap_or_else(|| "windres".into());
        let mut cmd = Command::new(windres);
        cmd.current_dir(&out);
        if rc.is_some() {
            cmd.args(["-J", "res", "-i", "music.res"]);
        } else {
            cmd.args(["-J", "rc", "-i", "music.rc", "-c", "65001"]);
        }
        run(cmd.args(["-O", "coff", "-o", "music.o"]));
        "music.o"
    };
    println!("cargo:rustc-link-arg-bins={}", out.join(resource).display());
}
