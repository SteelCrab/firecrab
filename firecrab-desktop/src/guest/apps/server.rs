//! Install the matching window server before opening its binary stream.

use std::time::Duration;

use base64::{Engine, engine::general_purpose::STANDARD};
use sha2::{Digest, Sha256};

use super::super::shell::{Lack, Limit};
use super::{Apps, Problem};

pub(super) const START: &str = "exec /usr/local/lib/firecrab/fc-window";

pub(super) const CHECK: &str = r#"
command -v dbus-run-session >/dev/null || { echo no-dbus; exit 0; }
uname -m || exit 1
file=/usr/local/lib/firecrab/fc-window
if [ -f "$file" ] && [ -x "$file" ] && [ ! -L "$file" ]; then
    sha256sum "$file" 2>/dev/null || :
fi
"#;

fn image(arch: &str) -> Result<&'static [u8], Problem> {
    match arch {
        #[cfg(fc_screen)]
        "aarch64" => Ok(include_bytes!(env!("FC_WINDOW_AARCH64"))),
        #[cfg(fc_screen)]
        "x86_64" => Ok(include_bytes!(env!("FC_WINDOW_X86_64"))),
        #[cfg(not(fc_screen))]
        "aarch64" | "x86_64" => Err(Problem::WindowMissing),
        _ => Err(Problem::WindowArchitecture),
    }
}

fn upload(bytes: &[u8], hash: &str) -> String {
    // A second launch can install the same image while this one is in flight.
    format!(
        r#"set -eu
dir=/usr/local/lib/firecrab
mkdir -p "$dir"
[ ! -L "$dir" ]
new=$(mktemp "$dir/.fc-window.XXXXXX")
trap 'rm -f "$new"' EXIT
base64 -d > "$new" <<'DATA'
{}
DATA
printf '%s  %s\n' '{hash}' "$new" | sha256sum -c - >/dev/null
chmod 755 "$new"
mv -fT "$new" "$dir/fc-window"
"#,
        STANDARD.encode(bytes)
    )
}

impl Apps<'_> {
    pub(super) fn install_window(&self, text: &str) -> Result<(), Problem> {
        let limit = Limit {
            time: Duration::from_secs(30),
            bytes: 8192,
        };
        let mut fields = text.split_ascii_whitespace();
        let arch = fields.next().ok_or(Problem::WindowInstall)?;
        if arch == "no-dbus" {
            return Err(Lack::Windows.into());
        }
        let bytes = image(arch)?;
        let hash = format!("{:x}", Sha256::digest(bytes));
        if fields.next() == Some(&hash) {
            return Ok(());
        }
        let result = self
            .shell
            .run(&self.vm, &upload(bytes, &hash), &[], limit)?;
        if result.code != 0 {
            return Err(Problem::WindowInstall);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::guest::shell::{End, Line, Output, Place, Shell, Stop};
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct Sandbox(AtomicUsize);

    impl Shell for Sandbox {
        fn run(&self, _: &Place, script: &str, _: &[&str], _: Limit) -> Result<Output, Lack> {
            if script.contains(" BEGIN family") {
                let word = script
                    .split_once("printf '")
                    .unwrap()
                    .1
                    .split_once(' ')
                    .unwrap()
                    .0;
                return Ok(Output {
                    code: 0,
                    out: format!("{word} BEGIN family\napt\n{word} END family 0\n").into_bytes(),
                    err: vec![],
                });
            }
            self.0.fetch_add(1, Ordering::SeqCst);
            Ok(Output {
                code: 1,
                out: vec![],
                err: vec![],
            })
        }

        fn follow(&self, _: &Place, _: &str, _: &[&str], _: &Stop, _: &mut dyn FnMut(Line)) -> End {
            unreachable!()
        }
    }

    #[test]
    fn a_missing_bus_or_an_unsupported_processor_never_starts_an_upload() {
        let guest = Sandbox(AtomicUsize::new(0));
        let apps = Apps::connect(
            &guest,
            Place {
                on: true,
                ..Place::default()
            },
        )
        .unwrap();
        assert_eq!(
            apps.install_window("no-dbus"),
            Err(Problem::Access(Lack::Windows))
        );
        assert_eq!(
            apps.install_window("riscv64"),
            Err(Problem::WindowArchitecture)
        );
        assert_eq!(apps.install_window(""), Err(Problem::WindowInstall));
        assert_eq!(guest.0.load(Ordering::SeqCst), 0);
    }

    #[cfg(fc_screen)]
    #[test]
    fn the_same_server_is_reused_and_an_unwritable_folder_has_a_specific_message() {
        let guest = Sandbox(AtomicUsize::new(0));
        let apps = Apps::connect(
            &guest,
            Place {
                on: true,
                ..Place::default()
            },
        )
        .unwrap();
        for arch in ["aarch64", "x86_64"] {
            let hash = Sha256::digest(image(arch).unwrap());
            apps.install_window(&format!("{arch}\n{hash:x}  fc-window\n"))
                .unwrap();
        }
        assert_eq!(guest.0.load(Ordering::SeqCst), 0);
        assert_eq!(
            apps.install_window("aarch64\nold"),
            Err(Problem::WindowInstall)
        );
        assert_eq!(guest.0.load(Ordering::SeqCst), 1);
    }
}
