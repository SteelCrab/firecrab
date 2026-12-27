use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

/// Write a program that a test runs.
///
/// A child process writes it. If this process had the file open for writing, a program
/// that another test starts at that time could inherit the open file. Linux then refuses
/// to run the new program with "Text file busy".
pub(crate) fn write_program(path: impl AsRef<Path>, text: impl AsRef<[u8]>) {
    let mut writer = Command::new("/bin/sh")
        .args(["-c", r#"cat > "$1" && chmod 755 "$1""#, "sh"])
        .arg(path.as_ref())
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    writer
        .stdin
        .take()
        .unwrap()
        .write_all(text.as_ref())
        .unwrap();
    assert!(writer.wait().unwrap().success());
}
