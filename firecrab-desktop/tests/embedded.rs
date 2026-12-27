//! Guest scripts are written verbatim, even when the host checkout is on Windows.

use std::fs;
use std::path::Path;

fn check_scripts(dir: &Path) -> std::io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        if path.is_dir() {
            check_scripts(&path)?;
        } else if matches!(
            path.extension().and_then(|ext| ext.to_str()),
            Some("sh" | "awk" | "ps1")
        ) {
            assert!(
                !fs::read(&path)?.contains(&b'\r'),
                "CR in {}",
                path.display()
            );
        }
    }
    Ok(())
}

#[test]
fn embedded_scripts_keep_unix_line_endings() -> std::io::Result<()> {
    check_scripts(Path::new("src"))?;
    check_scripts(Path::new("assets"))
}
