fn main() -> Result<(), embed_resource::CompilationResult> {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rustc-check-cfg=cfg(fc_screen)");
    println!("cargo:rerun-if-env-changed=FC_SCREEN_DIR");
    let release = std::env::var("PROFILE").as_deref() == Ok("release");
    if let Some(dir) = std::env::var_os("FC_SCREEN_DIR") {
        let dir = std::path::absolute(dir).expect("screen folder");
        if release {
            let sums = dir.join("SHA256SUMS");
            assert!(sums.is_file(), "Missing {}", sums.display());
            println!("cargo:rerun-if-changed={}", sums.display());
        }
        let files = [
            ("FC_SCREEN_AARCH64", "fc-screen-aarch64"),
            ("FC_SCREEN_X86_64", "fc-screen-x86_64"),
            ("FC_WINDOW_AARCH64", "fc-window-aarch64"),
            ("FC_WINDOW_X86_64", "fc-window-x86_64"),
        ];
        for (name, file) in files {
            let path = dir.join(file);
            assert!(
                path.is_file() && path.metadata().is_ok_and(|m| m.len() > 0),
                "Missing or empty {}",
                path.display()
            );
            println!("cargo:rustc-env={name}={}", path.display());
            println!("cargo:rerun-if-changed={}", path.display());
        }
        println!("cargo:rustc-cfg=fc_screen");
    } else if release {
        panic!("Set FC_SCREEN_DIR to the output of packaging/screen.sh before a release build");
    }
    println!("cargo:rerun-if-changed=src/lang");
    let mut files = Vec::new();
    for entry in std::fs::read_dir("src/lang").expect("language folder") {
        let path = entry.expect("language file").path();
        if path.extension().is_some_and(|ext| ext == "json") {
            let tag = path
                .file_stem()
                .and_then(|name| name.to_str())
                .expect("language tag");
            files.push(format!(r#"({tag:?}, include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/src/lang/{tag}.json")))"#));
        }
    }
    files.sort();
    let out = std::path::PathBuf::from(std::env::var_os("OUT_DIR").expect("build folder"));
    std::fs::write(out.join("languages.rs"), format!("&[{}]", files.join(",")))
        .expect("language list");

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return Ok(());
    }
    println!("cargo:rerun-if-changed=firecrab.rc");
    println!("cargo:rerun-if-changed=assets/icon.ico");
    let icon = std::path::absolute("assets/icon.ico").expect("icon path");
    let template = include_str!("firecrab.rc")
        .replace("@ICON@", &icon.to_string_lossy().replace('\\', "\\\\"))
        .replace("@VERSION@", env!("CARGO_PKG_VERSION"))
        .replace(
            "@NUMBERS@",
            concat!(
                env!("CARGO_PKG_VERSION_MAJOR"),
                ",",
                env!("CARGO_PKG_VERSION_MINOR"),
                ",",
                env!("CARGO_PKG_VERSION_PATCH"),
                ",0"
            ),
        );
    for (program, description) in [
        ("firecrab-desktop", "Firecrab"),
        ("firecrab-ui", "Firecrab UI"),
    ] {
        let file = out.join(format!("{program}.rc"));
        let resource = template
            .replace("@PROGRAM@", program)
            .replace("@DESCRIPTION@", description);
        std::fs::write(&file, resource).expect("Windows resource");
        embed_resource::compile_for(&file, [program], embed_resource::NONE).manifest_required()?;
    }
    Ok(())
}
