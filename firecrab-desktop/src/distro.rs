//! What a sandbox runs, for people: the image `ubuntu-rootfs-26.04` is "Ubuntu 26.04" and
//! has Ubuntu's logo.

/// The logos come from Simple Icons (CC0). They are trademarks of the distributions, and
/// here they only say what a sandbox runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Logo {
    Alpine,
    Debian,
    Fedora,
    Rocky,
    Ubuntu,
    Alma,
    Suse,
    Arch,
    Amazon,
    Oracle,
    Kali,
    /// A Linux without a logo here.
    Linux,
}

impl Logo {
    pub const ALL: [Self; 12] = [
        Self::Alpine,
        Self::Debian,
        Self::Fedora,
        Self::Rocky,
        Self::Ubuntu,
        Self::Alma,
        Self::Suse,
        Self::Arch,
        Self::Amazon,
        Self::Oracle,
        Self::Kali,
        Self::Linux,
    ];

    /// "alpine"
    pub fn key(self) -> &'static str {
        match self {
            Self::Alpine => "alpine",
            Self::Debian => "debian",
            Self::Fedora => "fedora",
            Self::Rocky => "rocky",
            Self::Ubuntu => "ubuntu",
            Self::Alma => "almalinux",
            Self::Suse => "opensuse",
            Self::Arch => "archlinux",
            Self::Amazon => "amazonlinux",
            Self::Oracle => "oraclelinux",
            Self::Kali => "kalilinux",
            Self::Linux => "linux",
        }
    }

    /// Its outline as the `d` of an SVG path, in a 24 x 24 box. In the arcs the two flags
    /// stay apart from the numbers around them ("0 0 1 2", not "0 012"), or podbag-ui cannot
    /// read them.
    pub fn outline(self) -> &'static str {
        let svg = match self {
            Self::Alpine => include_str!("../assets/logos/alpine.svg"),
            Self::Debian => include_str!("../assets/logos/debian.svg"),
            Self::Fedora => include_str!("../assets/logos/fedora.svg"),
            Self::Rocky => include_str!("../assets/logos/rocky.svg"),
            Self::Ubuntu => include_str!("../assets/logos/ubuntu.svg"),
            Self::Alma => include_str!("../assets/logos/almalinux.svg"),
            Self::Suse => include_str!("../assets/logos/opensuse.svg"),
            Self::Arch => include_str!("../assets/logos/archlinux.svg"),
            Self::Amazon => include_str!("../assets/logos/amazonlinux.svg"),
            Self::Oracle => include_str!("../assets/logos/oraclelinux.svg"),
            Self::Kali => include_str!("../assets/logos/kalilinux.svg"),
            Self::Linux => include_str!("../assets/logos/linux.svg"),
        };
        svg.split_once(" d=\"")
            .and_then(|(_, rest)| rest.split_once('"'))
            .map_or("", |(outline, _)| outline)
    }
}

/// How the word for the distribution starts in the name of an image, the distribution's
/// name and logo, and the logo's color on light and on dark.
type Brand = (&'static str, &'static str, Logo, (u32, u32));
const KNOWN: [Brand; 11] = [
    ("alpine", "Alpine", Logo::Alpine, (0x0d597f, 0x58a6d0)),
    ("debian", "Debian", Logo::Debian, (0xb8123e, 0xec5a7c)),
    ("fedora", "Fedora", Logo::Fedora, (0x3c6eb4, 0x74a5e4)),
    ("rocky", "Rocky Linux", Logo::Rocky, (0x0b8f64, 0x34c796)),
    ("almalinux", "AlmaLinux", Logo::Alma, (0x116a87, 0x50b9da)),
    ("opensuse", "openSUSE", Logo::Suse, (0x488428, 0x85c757)),
    ("archlinux", "Arch Linux", Logo::Arch, (0x147eb7, 0x54b7ec)),
    (
        "amazonlinux",
        "Amazon Linux",
        Logo::Amazon,
        (0xa35d00, 0xffad36),
    ),
    (
        "oraclelinux",
        "Oracle Linux",
        Logo::Oracle,
        (0xc74634, 0xff8069),
    ),
    ("kalilinux", "Kali Linux", Logo::Kali, (0x4385b9, 0x76baef)),
    ("ubuntu", "Ubuntu", Logo::Ubuntu, (0xe95420, 0xf0683a)),
];

#[derive(Clone, Debug, PartialEq)]
pub struct Distro {
    pub name: String,
    pub logo: Logo,
    colors: (u32, u32),
}

/// `image` without the digest and the kernel that tell one build of it from another.
fn without_build(image: &str) -> &str {
    let end = |image: &'_ str, mark: &str, part_of: fn(char) -> bool| {
        let (start, build) = image.rsplit_once(mark)?;
        build.chars().all(part_of).then_some(start.len())
    };
    let kernel = end(image, "-kernel-", |c| c.is_ascii_digit() || c == '.');
    let image = &image[..kernel.unwrap_or(image.len())];
    let digest = end(image, "-sha256-", |c| c.is_ascii_hexdigit());
    &image[..digest.unwrap_or(image.len())]
}

fn known(word: &str) -> Option<&'static Brand> {
    let word = match word {
        "alma" => "almalinux",
        "leap" | "suse" | "tumbleweed" => "opensuse",
        "arch" => "archlinux",
        "amazon" | "amzn" => "amazonlinux",
        "oracle" => "oraclelinux",
        "kali" => "kalilinux",
        other => other,
    };
    KNOWN.iter().find(|(start, ..)| word.starts_with(start))
}

impl Distro {
    pub(crate) fn order(image: &str) -> (u8, std::cmp::Reverse<Vec<u32>>) {
        let mut words = without_build(image).split(['-', ':', '/']);
        let first = words.next().unwrap_or_default();
        let Some((_, _, logo, _)) = known(first) else {
            let rank = if words.any(|word| known(word).is_some()) {
                11
            } else {
                12
            };
            return (rank, std::cmp::Reverse(Vec::new()));
        };
        let rank = match logo {
            Logo::Ubuntu => 0,
            Logo::Debian => 1,
            Logo::Fedora => 2,
            Logo::Alpine => 3,
            Logo::Rocky => 4,
            Logo::Alma => 5,
            Logo::Suse => 6,
            Logo::Arch => 7,
            Logo::Amazon => 8,
            Logo::Oracle => 9,
            Logo::Kali => 10,
            Logo::Linux => 12,
        };
        let version = words.find_map(|word| {
            word.split('.')
                .map(str::parse)
                .collect::<Result<Vec<u32>, _>>()
                .ok()
        });
        (rank, std::cmp::Reverse(version.unwrap_or_default()))
    }

    pub fn of(image: &str) -> Self {
        let image = without_build(image);
        let words: Vec<&str> = image.split(['-', ':', '/']).collect();
        for (index, word) in words.iter().enumerate() {
            let known = known(word);
            let Some(&(start, name, logo, colors)) = known else {
                continue;
            };
            // `node-22-alpine` runs Alpine, and its name says more than "Alpine" does.
            if index > 0 {
                let name = image.to_owned();
                return Self { name, logo, colors };
            }
            let rest = words[1..].iter().filter(|word| {
                !matches!(**word, "rootfs" | "latest" | "linux")
                    && !word.starts_with(start)
                    && !matches!((logo, **word), (Logo::Kali, "kali" | "rolling"))
            });
            let mut name = name.to_owned();
            if logo == Logo::Suse && matches!(*word, "leap" | "tumbleweed") {
                name.push(' ');
                name.push_str(word);
            }
            for word in rest {
                name.push(' ');
                name.push_str(word);
            }
            if logo == Logo::Suse
                && let Some(first) = name.get_mut("openSUSE ".len().."openSUSE ".len() + 1)
            {
                first.make_ascii_uppercase();
            }
            return Self { name, logo, colors };
        }
        Self {
            name: image.to_owned(),
            logo: Logo::Linux,
            colors: (crate::images::ink(false), crate::images::ink(true)),
        }
    }

    /// The color of the logo as 0xRRGGBB.
    pub fn color(&self, dark: bool) -> u32 {
        if dark { self.colors.1 } else { self.colors.0 }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_logo_has_an_outline() {
        for logo in Logo::ALL {
            assert!(logo.outline().starts_with('M'), "{logo:?}");
        }
    }

    #[test]
    fn images_get_the_name_and_logo_of_their_distribution() {
        for (image, name, logo) in [
            ("almalinux-9", "AlmaLinux 9", Logo::Alma),
            ("opensuse/leap:16.0", "openSUSE Leap 16.0", Logo::Suse),
            ("opensuse-tumbleweed", "openSUSE Tumbleweed", Logo::Suse),
            ("opensuse", "openSUSE", Logo::Suse),
            ("leap-16.0", "openSUSE Leap 16.0", Logo::Suse),
            (
                "opensuse/tumbleweed:latest",
                "openSUSE Tumbleweed",
                Logo::Suse,
            ),
            ("archlinux-base", "Arch Linux base", Logo::Arch),
            ("amazonlinux-2023", "Amazon Linux 2023", Logo::Amazon),
            ("oraclelinux:9", "Oracle Linux 9", Logo::Oracle),
            ("kalilinux-kali-rolling-latest", "Kali Linux", Logo::Kali),
            ("ubuntu-26.04", "Ubuntu 26.04", Logo::Ubuntu),
            ("ubuntu-rootfs-26.04", "Ubuntu 26.04", Logo::Ubuntu),
            ("ubuntu-latest", "Ubuntu", Logo::Ubuntu),
            ("ubuntu", "Ubuntu", Logo::Ubuntu),
            ("alpine-3.24.1", "Alpine 3.24.1", Logo::Alpine),
            ("rocky-9.8", "Rocky Linux 9.8", Logo::Rocky),
            ("rockylinux-rockylinux-9", "Rocky Linux 9", Logo::Rocky),
            ("debian-bookworm-slim", "Debian bookworm slim", Logo::Debian),
            (
                "quay.io-fedora-fedora-42",
                "quay.io-fedora-fedora-42",
                Logo::Fedora,
            ),
            ("node-22-alpine", "node-22-alpine", Logo::Alpine),
            ("ubuntu-sha256-86eb1bc10597", "Ubuntu", Logo::Ubuntu),
            (
                "ubuntu-sha256-86eb1bc10597-kernel-7.3.1",
                "Ubuntu",
                Logo::Ubuntu,
            ),
            ("shop-api-sha256-41496c33df82", "shop-api", Logo::Linux),
            ("my-kernel-build-1.0", "my-kernel-build-1.0", Logo::Linux),
            ("worker-image", "worker-image", Logo::Linux),
            ("", "", Logo::Linux),
        ] {
            let distro = Distro::of(image);
            assert_eq!((distro.name.as_str(), distro.logo), (name, logo), "{image}");
        }
    }
}
