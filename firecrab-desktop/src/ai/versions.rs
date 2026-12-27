use super::Provider;

pub const CODEX_LOGIN: &str = "codex login --device-auth";
pub const CODEX: &str = "0.180.0";
pub const CLAUDE: &str = "2.1.358";

pub fn oldest(provider: Provider) -> Option<&'static str> {
    match provider {
        Provider::Codex => Some(CODEX),
        Provider::Claude => Some(CLAUDE),
        _ => None,
    }
}
pub fn supported(provider: Provider, version: &str) -> bool {
    fn parts(value: &str) -> Option<[u32; 3]> {
        let mut words = value.split(['.', '-']);
        Some([
            words.next()?.parse().ok()?,
            words.next()?.parse().ok()?,
            words.next()?.parse().ok()?,
        ])
    }
    let Some(min) = oldest(provider).and_then(parts) else {
        return false;
    };
    parts(version).is_some_and(|n| n >= min)
}
