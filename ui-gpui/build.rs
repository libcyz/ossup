use std::env;
use std::path::PathBuf;
use std::process::Command;

#[cfg(not(windows))]
fn emit_pkg_config_lib_dirs(pkg: &str) {
    if let Ok(out) = Command::new("pkg-config")
        .args(["--libs-only-L", pkg])
        .output()
    {
        if out.status.success() {
            for tok in String::from_utf8_lossy(&out.stdout).split_whitespace() {
                if let Some(dir) = tok.strip_prefix("-L") {
                    if !dir.is_empty() {
                        println!("cargo:rustc-link-search=native={dir}");
                    }
                }
            }
        }
    }
}

fn main() {
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let core_dir = manifest_dir.join("../core");
    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());
    let build_dir = out_dir.join("libossup-build");

    for var in [
        "CMAKE_TOOLCHAIN_FILE",
        "VCPKG_TARGET_TRIPLET",
        "VCPKG_INSTALLED_DIR",
        "CMAKE_PREFIX_PATH",
        "OPENSSL_ROOT_DIR",
        "CMAKE_OSX_ARCHITECTURES",
        "OSSUP_ENABLE_MPV",
        "OSSUP_VCPKG_LIB_DIR",
    ] {
        println!("cargo:rerun-if-env-changed={var}");
    }

    for rel in [
        "CMakeLists.txt",
        "include/ossup.h",
        "src/internal/buf.h",
        "src/internal/buf.c",
        "src/internal/pal.h",
        "src/internal/pal_posix.c",
        "src/internal/pal_win32.c",
        "src/internal/client.h",
        "src/util.c",
        "src/cfg.c",
        "src/sign.c",
        "src/http.c",
        "src/list.c",
        "src/preview.c",
        "src/zip_remote.c",
        "src/direct.c",
        "src/stream_proxy.c",
        "src/media.c",
        "src/transfer.c",
    ] {
        println!("cargo:rerun-if-changed={}", core_dir.join(rel).display());
    }

    let profile = if env::var("PROFILE").as_deref() == Ok("release") {
        "Release"
    } else {
        "Debug"
    };

    let mpv_enabled = env::var("OSSUP_ENABLE_MPV")
        .map(|v| !matches!(v.to_ascii_lowercase().as_str(), "0" | "off" | "false"))
        .unwrap_or(true);

    let mut cfg = Command::new("cmake");
    cfg.arg("-S")
        .arg(&core_dir)
        .arg("-B")
        .arg(&build_dir)
        .arg(format!("-DCMAKE_BUILD_TYPE={profile}"))
        .arg("-DOSSUP_ENABLE_ASAN=OFF")
        .arg("-DOSSUP_BUILD_TESTS=OFF")
        .arg(format!(
            "-DOSSUP_ENABLE_MPV={}",
            if mpv_enabled { "ON" } else { "OFF" }
        ));

    for var in [
        "CMAKE_TOOLCHAIN_FILE",
        "VCPKG_TARGET_TRIPLET",
        "CMAKE_PREFIX_PATH",
        "OPENSSL_ROOT_DIR",
        "CMAKE_OSX_ARCHITECTURES",
    ] {
        if let Ok(val) = env::var(var) {
            if !val.trim().is_empty() {
                cfg.arg(format!("-D{var}={val}"));
            }
        }
    }

    let status = cfg.status().expect("failed to run cmake for libossup");
    assert!(status.success(), "cmake configure for libossup failed");

    let status = Command::new("cmake")
        .arg("--build")
        .arg(&build_dir)
        .arg("--config")
        .arg(profile)
        .arg("--target")
        .arg("ossup")
        .status()
        .expect("failed to build libossup");
    assert!(status.success(), "cmake build for libossup failed");

    println!("cargo:rustc-link-search=native={}", build_dir.display());
    #[cfg(windows)]
    println!(
        "cargo:rustc-link-search=native={}",
        build_dir.join(profile).display()
    );
    println!("cargo:rustc-link-lib=static=ossup");
    println!("cargo:rustc-link-lib=static=ossup_vendor");

    #[cfg(target_os = "macos")]
    {
        println!("cargo:rustc-link-lib=iconv");
        if let Ok(dir) = env::var("OPENSSL_ROOT_DIR") {
            let lib = PathBuf::from(dir).join("lib");
            if lib.is_dir() {
                println!("cargo:rustc-link-search=native={}", lib.display());
            }
        }
        for fallback in [
            "/opt/homebrew/opt/openssl@3/lib",
            "/opt/homebrew/lib",
            "/usr/local/opt/openssl@3/lib",
            "/usr/local/lib",
        ] {
            if PathBuf::from(fallback).is_dir() {
                println!("cargo:rustc-link-search=native={fallback}");
            }
        }
    }

    #[cfg(not(windows))]
    {
        for pkg in ["libcrypto", "libcurl", "zlib"] {
            emit_pkg_config_lib_dirs(pkg);
        }
        println!("cargo:rustc-link-lib=curl");
        println!("cargo:rustc-link-lib=crypto");
        println!("cargo:rustc-link-lib=z");
        #[cfg(target_os = "linux")]
        println!("cargo:rustc-link-lib=dl");
    }

    #[cfg(windows)]
    {
        let mut lib_dirs: Vec<PathBuf> = Vec::new();
        if let Ok(d) = env::var("OSSUP_VCPKG_LIB_DIR") {
            if !d.trim().is_empty() {
                lib_dirs.push(PathBuf::from(d));
            }
        }
        let triplet = env::var("VCPKG_TARGET_TRIPLET").unwrap_or_else(|_| "x64-windows".into());
        if let Ok(root) = env::var("VCPKG_INSTALLED_DIR") {
            lib_dirs.push(PathBuf::from(root).join(&triplet).join("lib"));
        }
        if let Ok(root) = env::var("VCPKG_ROOT").or_else(|_| env::var("VCPKG_INSTALLATION_ROOT")) {
            lib_dirs.push(PathBuf::from(root).join("installed").join(&triplet).join("lib"));
        }
        for d in &lib_dirs {
            if d.is_dir() {
                println!("cargo:rustc-link-search=native={}", d.display());
            }
        }
        let curl_lib = if lib_dirs.iter().any(|d| d.join("libcurl_imp.lib").is_file()) {
            "libcurl_imp"
        } else {
            "libcurl"
        };
        let zlib_lib = if lib_dirs.iter().any(|d| d.join("libz.lib").is_file()) {
            "libz"
        } else {
            "zlib"
        };
        println!("cargo:rustc-link-lib={curl_lib}");
        println!("cargo:rustc-link-lib=libcrypto");
        println!("cargo:rustc-link-lib={zlib_lib}");
        for sys in ["ws2_32", "crypt32", "advapi32", "bcrypt", "user32", "normaliz", "wldap32"] {
            println!("cargo:rustc-link-lib={sys}");
        }

        let assets_dir = manifest_dir.join("assets");
        let rc_file = assets_dir.join("ossup.rc");
        println!("cargo:rerun-if-changed={}", rc_file.display());
        println!(
            "cargo:rerun-if-changed={}",
            assets_dir.join("icon.ico").display()
        );
        println!(
            "cargo:rerun-if-changed={}",
            assets_dir.join("ossup.manifest.xml").display()
        );
        embed_resource::compile(&rc_file, embed_resource::ParamsIncludeDirs([&assets_dir]))
            .manifest_required()
            .unwrap();
    }
}
