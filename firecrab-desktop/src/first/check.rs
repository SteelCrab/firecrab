use super::*;
use std::env;

fn absolute(name: &str) -> Option<PathBuf> {
    env::var_os(name)
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
}

pub(crate) fn folder() -> Option<PathBuf> {
    if cfg!(windows) {
        absolute("LOCALAPPDATA")
            .map(|p| p.join("Programs/firecrab/bin"))
            .or_else(|| absolute("USERPROFILE").map(|p| p.join("firecrab/bin")))
    } else {
        Some(absolute("HOME")?.join(".local/bin"))
    }
}

pub(super) fn install_folder(dir: &Path, linux: bool) -> Option<PathBuf> {
    if linux {
        // Service installation supplies the permanent command on PATH.
        Some(dir.to_owned())
    } else {
        folder()
    }
}

#[cfg(target_os = "linux")]
pub(crate) fn service_command() -> Option<PathBuf> {
    let prefix = absolute("PREFIX").unwrap_or_else(|| PathBuf::from("/usr/local"));
    installed().then(|| prefix.join("bin/firecrab"))
}

pub(super) fn directory() -> Option<PathBuf> {
    Some(crate::settings::folder()?.join("firecrab-desktop/setup"))
}

impl Plan {
    // Called by the snapshot reader, never on a drawing thread.
    pub(crate) fn check(path: Option<&Path>, words: Words) -> Trouble {
        let installed = installed();
        if path.is_some() && installed {
            return Trouble::ServiceOff;
        }
        let Some(dir) = directory() else {
            return Trouble::Other(words.t("setup.folder").into());
        };
        let Some(bin) = install_folder(&dir, cfg!(target_os = "linux")) else {
            return Trouble::Other(words.t("setup.folder").into());
        };
        let (computer, blocked) = computer();
        let version =
            path.map(|p| crate::cli::version(p, words).unwrap_or_else(|| "firecrab".into()));
        let cli = path
            .map(Path::to_owned)
            .unwrap_or_else(|| bin.join(format!("firecrab{}", env::consts::EXE_SUFFIX)));
        Trouble::Setup(Box::new(Plan {
            computer,
            blocked,
            cli,
            dir,
            version,
            installed,
            sample: false,
        }))
    }
}

#[cfg(target_os = "macos")]
fn computer() -> (String, Option<Text>) {
    use objc2::runtime::AnyClass;
    #[link(name = "Virtualization", kind = "framework")]
    unsafe extern "C" {}
    let version = Command::new("/usr/bin/sw_vers")
        .arg("-productVersion")
        .output()
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
        .unwrap_or_default();
    let apple = cfg!(target_arch = "aarch64")
        || Command::new("/usr/sbin/sysctl")
            .args(["-n", "hw.optional.arm64"])
            .output()
            .is_ok_and(|o| o.stdout.starts_with(b"1"));
    let reason = if !apple {
        Some("setup.intel")
    } else if version
        .split('.')
        .next()
        .and_then(|s| s.parse::<u32>().ok())
        .is_some_and(|n| n < 15)
    {
        Some("setup.macos")
    } else if let Some(class) = AnyClass::get(c"VZGenericPlatformConfiguration") {
        // SAFETY: NSObject implements respondsToSelector: for class objects and returns BOOL.
        let available: bool = unsafe {
            objc2::msg_send![class, respondsToSelector: objc2::sel!(isNestedVirtualizationSupported)]
        };
        if available {
            // SAFETY: The class implements this argument-free BOOL getter on macOS 15 or newer.
            let supported: bool =
                unsafe { objc2::msg_send![class, isNestedVirtualizationSupported] };
            (!supported).then_some("setup.nested")
        } else {
            Some("setup.macos")
        }
    } else {
        None
    };
    (
        format!(
            "macOS {version} · {}",
            if apple { "Apple silicon" } else { "Intel" }
        ),
        reason,
    )
}

#[cfg(windows)]
fn computer() -> (String, Option<Text>) {
    (format!("Windows · {}", env::consts::ARCH), None)
}

#[cfg(target_os = "linux")]
fn computer() -> (String, Option<Text>) {
    (
        format!("Linux · {}", env::consts::ARCH),
        (!Path::new("/dev/kvm").exists()).then_some("setup.kvm"),
    )
}

#[cfg(target_os = "linux")]
pub(super) fn installed() -> bool {
    let units = absolute("UNITDIR").unwrap_or_else(|| PathBuf::from("/etc/systemd/system"));
    units_installed(&units)
}

#[cfg(any(test, target_os = "linux"))]
pub(super) fn units_installed(units: &Path) -> bool {
    units.join("firecrab-api.service").is_file()
        && ["firecrab-helper.service", "firecrab-net-helper.service"]
            .iter()
            .any(|name| units.join(name).is_file())
}

#[cfg(any(target_os = "macos", windows))]
pub(super) fn installed() -> bool {
    #[cfg(target_os = "macos")]
    let root = absolute("HOME").map(|p| p.join("Library/Application Support"));
    #[cfg(windows)]
    let root = absolute("LOCALAPPDATA");
    let home = absolute("FIRECRAB_MICROMANAGER_HOME")
        .or_else(|| root.map(|p| p.join("Firecrab/micromanager")));
    let Some(home) = home else { return false };
    if home.join("settings.json").is_file() || home.join("runtime/controlled").is_file() {
        return true;
    }
    #[cfg(target_os = "macos")]
    {
        home.join("runtime/daemon.sh").is_file()
            && (absolute("HOME").is_some_and(|p| {
                p.join("Library/LaunchAgents/io.firecrab.micromanager.plist")
                    .is_file()
            }) || fs::read_dir(home.join("runtime")).is_ok_and(|mut entries| {
                entries.any(|entry| {
                    entry.is_ok_and(|e| e.path().extension().is_some_and(|s| s == "plist"))
                })
            }))
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        absolute("SystemRoot").is_some_and(|root| {
            Command::new(root.join("System32/schtasks.exe"))
                .creation_flags(0x0800_0000)
                .args(["/Query", "/TN", r"Firecrab\microManager", "/XML"])
                .output()
                .is_ok_and(|o| o.status.success())
        })
    }
}
