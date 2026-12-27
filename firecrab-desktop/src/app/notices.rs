//! Notifications contain the sandbox name only. Pass it as data, never as source.

use std::process::{Command, Stdio};

#[cfg(any(windows, test))]
const TOAST: &str = r#"
$ErrorActionPreference = 'Stop'
$id = 'SteelCrab.Firecrab'
$key = [Microsoft.Win32.Registry]::CurrentUser.CreateSubKey("Software\Classes\AppUserModelId\$id")
try {
    $key.SetValue('DisplayName', 'Firecrab')
    $key.SetValue('IconUri', $env:FIRECRAB_ICON)
} finally {
    $key.Dispose()
}
[Windows.UI.Notifications.ToastNotificationManager, Windows.UI.Notifications, ContentType=WindowsRuntime] > $null
$doc=[Windows.UI.Notifications.ToastNotificationManager]::GetTemplateContent(0x04)
$doc.GetElementsByTagName('text').Item(0).InnerText=$env:FIRECRAB_NOTICE
$toast=[Windows.UI.Notifications.ToastNotification]::new($doc)
[Windows.UI.Notifications.ToastNotificationManager]::CreateToastNotifier($id).Show($toast)"#;

pub(super) fn show(text: &str, hidden: bool) {
    #[cfg(target_os = "macos")]
    let mut app = {
        let mut app = Command::new("/usr/bin/osascript");
        let _ = hidden;
        app.args([
            "-e",
            r#"on run argv
display notification (item 1 of argv) with title "Firecrab"
end run"#,
            "--",
            text,
        ]);
        app
    };
    #[cfg(target_os = "linux")]
    let mut app = {
        if !hidden
            && Command::new("xdotool")
                .args(["getactivewindow", "getwindowpid"])
                .output()
                .is_ok_and(|o| {
                    String::from_utf8_lossy(&o.stdout).trim() == std::process::id().to_string()
                })
        {
            return;
        }
        let mut app = Command::new("notify-send");
        app.args(["--", "Firecrab", text]);
        app
    };
    #[cfg(windows)]
    let mut app = {
        use std::os::windows::process::CommandExt;
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            GetForegroundWindow, GetWindowThreadProcessId,
        };
        let mut pid = 0;
        // SAFETY: The handle is supplied by Windows and pid is writable for the duration of the call.
        unsafe {
            GetWindowThreadProcessId(GetForegroundWindow(), &mut pid);
        }
        if !hidden && pid == std::process::id() {
            return;
        }
        let mut app = Command::new("powershell.exe");
        app.creation_flags(0x08000000);
        let Ok(exe) = std::env::current_exe() else {
            return;
        };
        app.env("FIRECRAB_ICON", exe.with_file_name("Firecrab.ico"))
            .env("FIRECRAB_NOTICE", text)
            .args(["-NoProfile", "-NonInteractive", "-Command", TOAST]);
        app
    };
    let _ = app
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

#[test]
fn windows_registers_the_toast_identity_before_showing_it_and_removes_it_on_uninstall() {
    let manifest = include_str!("../../packaging/desktop.wxs");
    let key = r"Software\Classes\AppUserModelId\SteelCrab.Firecrab";
    assert!(TOAST.contains("$id = 'SteelCrab.Firecrab'"));
    assert!(TOAST.contains(r"Software\Classes\AppUserModelId\$id"));
    let (register, _) = TOAST.split_once("CreateToastNotifier($id)").unwrap();
    assert!(register.contains("SetValue('DisplayName'") && register.contains("SetValue('IconUri'"));
    assert!(manifest.contains(key));
    assert!(manifest.contains("removeOnUninstall"));
    assert!(manifest.contains(r#"Key="System.AppUserModel.ID" Value="SteelCrab.Firecrab""#));
}
