use crate::create::DOWNLOADS;
use crate::host::Abilities;

pub(super) fn choices(help: &str) -> [bool; DOWNLOADS.len()] {
    DOWNLOADS.map(|(_, reference, _)| {
        reference
            .split_once(':')
            .is_some_and(|(name, _)| supported(help, name))
    })
}

impl Abilities {
    pub(super) fn shell_distro(&self, reference: &'static str) -> Option<&'static str> {
        let index = DOWNLOADS
            .iter()
            .position(|(_, image, _)| *image == reference)?;
        self.distros[index].then_some(reference.split_once(':')?.0)
    }
}

fn supported(help: &str, name: &str) -> bool {
    let Some((_, distro)) = help.split_once("--distro ") else {
        return false;
    };
    let end = distro
        .lines()
        .skip(1)
        .find(|line| line.trim_start().starts_with('-'));
    let text = end
        .and_then(|line| distro.split_once(line))
        .map_or(distro, |(body, _)| body);
    text.split_once("[possible values:")
        .and_then(|(_, rest)| rest.split_once(']'))
        .is_some_and(|(values, _)| values.split(',').any(|value| value.trim() == name))
}

#[test]
fn only_the_distributions_listed_for_distro_are_offered_to_shell() {
    let help = "--distro <DISTRO> [possible values: ubuntu, debian,\n  alpine]\n --other [possible values: fedora]";
    assert!(supported(help, "debian"));
    assert!(supported(help, "alpine"));
    assert!(!supported(help, "fedora"));
    assert!(!supported(help, "deb"));
    assert!(!supported(
        "--distro <DISTRO>\n  --other [possible values: debian]",
        "debian"
    ));
}
