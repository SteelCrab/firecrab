//! An account is a catalog row and a number local to a sandbox.
use super::{Reach, versions};
use serde::{Deserialize, Serialize};
use std::num::NonZeroU16;

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Provider {
    row: Row,
    number: NonZeroU16,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Engine {
    Codex,
    Claude,
    Acp,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SignIn {
    ChatGpt,
    Claude,
    Paste,
    Device,
    Matching,
    DeviceOrKey,
    Key,
    Address,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Quota {
    Chat,
    Usage,
    Limits,
    None,
}

pub struct Download {
    pub arch: &'static str,
    pub musl: bool,
    pub size: u64,
    pub url: &'static str,
    pub sha256: &'static str,
}

pub struct Program {
    pub name: &'static str,
    pub version: &'static str,
    pub engine: Engine,
    pub builds: &'static [Download],
    pub glibc: u8,
    pub size: &'static str,
    pub terms: &'static str,
    pub bin: &'static str,
    pub args: &'static str,
    pub login: &'static str,
    pub logout: &'static str,
    pub settings: &'static str,
    pub mode: &'static str,
    pub silent: &'static [Reach],
    pub auth: Option<&'static str>,
}
const BASE: Program = Program {
    name: "",
    version: "",
    engine: Engine::Acp,
    builds: &[],
    glibc: 28,
    size: "",
    terms: "",
    bin: "",
    args: "",
    login: "",
    logout: "",
    settings: "",
    mode: "",
    silent: &[Reach::File],
    auth: None,
};
const CODEX: Program = Program {
    name: "codex",
    version: versions::CODEX,
    engine: Engine::Codex,
    logout: "logout",
    silent: &[],
    ..BASE
};
const CLAUDE: Program = Program {
    name: "claude",
    version: versions::CLAUDE,
    engine: Engine::Claude,
    login: "auth login",
    logout: "auth logout",
    silent: &[],
    ..BASE
};
const AGY: Program = Program {
    name: "agy",
    size: "122–134 MB",
    terms: "https://antigravity.google/terms",
    version: "1.6.4",
    builds: AGY_BUILDS,
    glibc: 26,
    bin: "antigravity",
    args: r#"--settings '{"toolPermission":"strict","agentMode":""}' acp --process-per-session"#,
    login: "login --no-browser",
    logout: "logout",
    settings: "AGY_CLI_DISABLE_AUTO_UPDATE=true AGY_CLI_FORCE_FILE_TOKEN_STORAGE=true",
    mode: "default",
    silent: &[],
    ..BASE
};
const GROK: Program = Program {
    name: "grok",
    size: "80–86 MB",
    terms: "https://x.ai/legal/terms-of-service",
    version: "1.0.116",
    builds: GROK_BUILDS,
    glibc: 0,
    bin: "grok",
    args: "--no-auto-update agent --no-leader stdio",
    login: "login --device-auth",
    logout: "logout",
    settings: r#"GROK_HOME="$base/grok" GROK_DISABLE_AUTOUPDATER=1"#,
    mode: "ask",
    silent: &[Reach::File, Reach::Command],
    ..BASE
};
const OPEN_CODE: Program = Program {
    name: "opencode",
    size: "126–130 MB",
    terms: "https://opencode.ai/legal/terms-of-service",
    version: "2.6.7",
    builds: OPEN_CODE_BUILDS,
    glibc: 34,
    bin: "opencode",
    args: "acp",
    login: "auth login opencode --method device --standalone",
    logout: "auth logout --standalone",
    settings: "OPENCODE_DISABLE_AUTOUPDATE=1 OPENCODE_DISABLE_FREE_MODELS=1 OPENCODE_DISABLE_PROJECT_CONFIG=1",
    ..BASE
};
const CURSOR: Program = Program {
    name: "cursor-agent",
    size: "172–175 MB",
    terms: "https://cursor.com/terms-of-service",
    version: "2026.12.23-045d656",
    builds: CURSOR_BUILDS,
    bin: "cursor-agent",
    args: "acp --trust",
    login: "login",
    logout: "logout",
    settings: r#"CURSOR_CONFIG_DIR="$base/cursor" NO_OPEN_BROWSER=1 CURSOR_DISABLE_AUTO_UPDATE=1 AGENT_CLI_CREDENTIAL_STORE=file"#,
    silent: &[Reach::File, Reach::Command],
    auth: Some("cursor_login"),
    ..BASE
};
const COPILOT: Program = Program {
    name: "copilot",
    size: "176–192 MB",
    terms: "https://github.com/github/copilot-cli/blob/main/LICENSE.md",
    version: "1.0.129",
    builds: COPILOT_BUILDS,
    bin: "copilot",
    args: "--acp --stdio --no-auto-update",
    login: "login --device-code",
    logout: "logout",
    settings: r#"COPILOT_HOME="$base/copilot" COPILOT_AUTO_UPDATE=false COPILOT_DISABLE_LOGIN_SHELL_ENV=1"#,
    auth: Some("copilot-login"),
    mode: "manual",
    ..BASE
};
const KIMI: Program = Program {
    name: "kimi",
    size: "65–66 MB",
    terms: "https://www.kimi.com/en/help/kimi-code/membership-guide",
    version: "2.11.1",
    builds: KIMI_BUILDS,
    bin: "kimi",
    args: "acp",
    login: "acp --login --region",
    logout: "logout",
    settings: r#"KIMI_CODE_HOME="$base/kimi" KIMI_CODE_NO_AUTO_UPDATE=1"#,
    mode: "default",
    silent: &[Reach::File, Reach::Command, Reach::Internet],
    ..BASE
};

pub struct Entry {
    pub name: &'static str,
    pub mark: &'static str,
    pub program: &'static Program,
    pub sign_in: SignIn,
    pub hosts: &'static [&'static str],
    pub keys: &'static [&'static str],
    pub ids: &'static [&'static str],
    pub quota: Quota,
}

macro_rules! catalog {
 ($($row:ident: ($name:literal,$mark:literal,$program:ident,$sign:ident,$hosts:expr,$keys:expr,$ids:expr,$quota:ident)),+ $(,)?)=>{
  #[derive(Clone,Copy,Debug,Eq,PartialEq,Hash)]
  enum Row {$($row),+}
  #[allow(non_upper_case_globals)]
  impl Provider {
   $(pub const $row: Self = Self{row:Row::$row,number:NonZeroU16::MIN};)+
   pub const ALL: [Self;18]=[$(Self::$row),+];
   pub fn entry(self)-> &'static Entry {
    match self.row {$(Row::$row=> &Entry{name:$name,mark:$mark,program:&$program,sign_in:SignIn::$sign,hosts:$hosts,keys:$keys,ids:$ids,quota:Quota::$quota}),+}
   }
   pub fn id(self)-> &'static str {match self.row {$(Row::$row=>stringify!($row)),+}}
  }
 }
}
catalog! {
 Codex: ("Codex","codex",CODEX,ChatGpt,&["openai.com","chatgpt.com"],&[],&[],Chat),
 Claude: ("Claude","claude",CLAUDE,Claude,&["claude.ai","anthropic.com"],&[],&[],Chat),
 Antigravity: ("Antigravity","antigravity",AGY,Paste,&["accounts.google.com","antigravity.google"],&[],&[],Usage),
 Grok: ("Grok (xAI)","grok",GROK,Device,&["grok.com","x.ai"],&[],&[],None),
 OpenCode: ("OpenCode Go","opencode",OPEN_CODE,DeviceOrKey,&["opencode.ai"],&["https://opencode.ai/console"],&["opencode-go"],Limits),
 MiniMax: ("MiniMax","minimax",OPEN_CODE,Key,&[],&["https://platform.minimax.io/console/keys","https://platform.minimaxi.com/user-center/basic-information/interface-key"],&["minimax-coding-plan","minimax-cn-coding-plan","minimax","minimax-cn"],None),
 Cursor: ("Cursor","cursor",CURSOR,Matching,&["cursor.com","cursor.sh"],&[],&[],None),
 Copilot: ("GitHub Copilot","copilot",COPILOT,Device,&["github.com"],&[],&[],None),
 Glm: ("GLM Coding Plan","glm",OPEN_CODE,Key,&[],&["https://z.ai/manage-apikey/apikey-list","https://open.bigmodel.cn/usercenter/proj-mgmt/apikeys"],&["zai-coding-plan","zhipuai-coding-plan","zai","zhipuai"],None),
 DeepSeek: ("DeepSeek API","deepseek",OPEN_CODE,Key,&[],&["https://platform.deepseek.com/api_keys"],&["deepseek"],None),
 Gemini: ("Gemini API","gemini",OPEN_CODE,Key,&[],&["https://aistudio.google.com/apikey"],&["google"],None),
 Qwen: ("Qwen","qwen",OPEN_CODE,Key,&[],&["https://modelstudio.console.alibabacloud.com/"],&["alibaba"],None),
 Mistral: ("Mistral","mistral",OPEN_CODE,Key,&[],&["https://console.mistral.ai/api-keys"],&["mistral"],None),
 OpenRouter: ("OpenRouter","openrouter",OPEN_CODE,Key,&[],&["https://openrouter.ai/settings/keys"],&["openrouter"],None),
 Groq: ("Groq","groq",OPEN_CODE,Key,&[],&["https://console.groq.com/keys"],&["groq"],None),
 Xai: ("xAI API","grok",OPEN_CODE,Key,&[],&["https://console.x.ai/"],&["xai"],None),
 Kimi: ("Kimi","kimi",KIMI,Device,&["kimi.ai","kimi.com"],&[],&[],None),
 Local: ("Local","laptop",OPEN_CODE,Address,&[],&[],&[],None),
}
impl Provider {
    pub fn first(self) -> Self {
        Self {
            number: NonZeroU16::MIN,
            ..self
        }
    }
    pub fn number(self) -> u16 {
        self.number.get()
    }
    pub fn numbered(self, number: u16) -> Option<Self> {
        Some(Self {
            number: NonZeroU16::new(number)?,
            ..self
        })
    }
    pub fn program(self) -> &'static Program {
        self.entry().program
    }
    pub fn own(self) -> bool {
        self.number() > 1 || self.program().engine == Engine::Acp
    }
    pub fn folder(self) -> String {
        format!("{}-{}", self.id().to_ascii_lowercase(), self.number())
    }
    pub fn integration(self, china: bool, api: bool) -> Option<&'static str> {
        self.entry()
            .ids
            .get(usize::from(china) + usize::from(api) * 2)
            .copied()
    }
    pub fn title(self, w: crate::words::Words) -> &'static str {
        if self.first() == Self::Local {
            w.t("ai.local")
        } else {
            self.entry().name
        }
    }
}
impl From<Provider> for String {
    fn from(p: Provider) -> Self {
        if p.number() == 1 {
            p.id().into()
        } else {
            format!("{}-{}", p.id(), p.number())
        }
    }
}
impl TryFrom<String> for Provider {
    type Error = &'static str;
    fn try_from(s: String) -> Result<Self, Self::Error> {
        let (name, n) = s.split_once('-').unwrap_or((&s, "1"));
        Self::ALL
            .into_iter()
            .find(|p| p.id() == name)
            .and_then(|p| p.numbered(n.parse().ok()?))
            .ok_or("invalid account")
    }
}
const OPEN_CODE_BUILDS: &[Download] = &[
    Download {
        arch: "aarch64",
        musl: true,
        size: 126516829,
        url: "https://github.com/anomalyco/opencode/releases/download/v2.6.7/opencode-linux-arm64-musl.tar.gz",
        sha256: "5395ecbc685f6ead39d783c8fbb9cbdd0fbbd09b6435283e1ca7cb15f96074cc",
    },
    Download {
        arch: "aarch64",
        musl: false,
        size: 127608651,
        url: "https://github.com/anomalyco/opencode/releases/download/v2.6.7/opencode-linux-arm64.tar.gz",
        sha256: "0dfa90d9c80b232d017b6d14432306e47ed491eb9e99efdf2a8c2b4e261ee184",
    },
    Download {
        arch: "x86_64",
        musl: true,
        size: 129238646,
        url: "https://github.com/anomalyco/opencode/releases/download/v2.6.7/opencode-linux-x64-musl.tar.gz",
        sha256: "18c3cc58bf2b81da9722d435e7af45609d194b3a504dc2cbf5806785176451a6",
    },
    Download {
        arch: "x86_64",
        musl: false,
        size: 129773307,
        url: "https://github.com/anomalyco/opencode/releases/download/v2.6.7/opencode-linux-x64.tar.gz",
        sha256: "528ca8f31e1260ac12e3a1898227637fec5254fd0286f0b56dbe740b8ba87217",
    },
];
const COPILOT_BUILDS: &[Download] = &[
    Download {
        arch: "aarch64",
        musl: false,
        size: 182604262,
        url: "https://github.com/github/copilot-cli/releases/download/v1.0.129/copilot-linux-arm64.tar.gz",
        sha256: "cf54443fc1a324fa72eb1a5a94f22f622252b54bf43af7c9d8e892f155ea6701",
    },
    Download {
        arch: "x86_64",
        musl: false,
        size: 188981323,
        url: "https://github.com/github/copilot-cli/releases/download/v1.0.129/copilot-linux-x64.tar.gz",
        sha256: "b505a3226876543e5f24a20fe00916b80ece8d349a78e7ab6d37dcb368bddf87",
    },
    Download {
        arch: "aarch64",
        musl: true,
        size: 176527702,
        url: "https://github.com/github/copilot-cli/releases/download/v1.0.129/copilot-linuxmusl-arm64.tar.gz",
        sha256: "0fb981542876c915b352628fdee195b1992b487d8baa4d1435ce792f6c2913ea",
    },
    Download {
        arch: "x86_64",
        musl: true,
        size: 191757564,
        url: "https://github.com/github/copilot-cli/releases/download/v1.0.129/copilot-linuxmusl-x64.tar.gz",
        sha256: "e89a2420568d3596f476c25b6093ff9fce313635bb0c38c2be1f82872f4646c3",
    },
];
const AGY_BUILDS: &[Download] = &[
    Download {
        arch: "aarch64",
        musl: false,
        size: 122308845,
        url: "https://storage.googleapis.com/antigravity-public/antigravity-cli/1.6.4-4620199824064512/linux-arm/cli_linux_arm64.tar.gz",
        sha256: "eeade1b2b4f13bb950c1eceea202ba3ed3476ddc09a356ee442c711293361564",
    },
    Download {
        arch: "x86_64",
        musl: false,
        size: 133361554,
        url: "https://storage.googleapis.com/antigravity-public/antigravity-cli/1.6.4-4620199824064512/linux-x64/cli_linux_x64.tar.gz",
        sha256: "67034c90fbd89a50bf474a1031c2aef8a4af9233ee9bab085a103636cd417ff0",
    },
];
const CURSOR_BUILDS: &[Download] = &[
    Download {
        arch: "aarch64",
        musl: false,
        size: 172343762,
        url: "https://downloads.cursor.com/lab/2026.12.23-045d656/linux/arm64/agent-cli-package.tar.gz",
        sha256: "9e4036633c7f34754a335156876a5bd257c97387e8f2de39277205ecbaaa004d",
    },
    Download {
        arch: "x86_64",
        musl: false,
        size: 174252700,
        url: "https://downloads.cursor.com/lab/2026.12.23-045d656/linux/x64/agent-cli-package.tar.gz",
        sha256: "a3e30342107d18925ec8f0caaddfdaea187ea05b7d8498259c34e3bbb5635094",
    },
];
const GROK_BUILDS: &[Download] = &[
    Download {
        arch: "aarch64",
        musl: false,
        size: 79756787,
        url: "https://x.ai/cli/grok-1.0.116-linux-aarch64.gz",
        sha256: "022c2aa1f02922cdb19cb2cfbc39830bb6fae21c3e53147cb4bffb08f22d86ce",
    },
    Download {
        arch: "x86_64",
        musl: false,
        size: 85255714,
        url: "https://x.ai/cli/grok-1.0.116-linux-x86_64.gz",
        sha256: "042653b4480e9f43e7de448e0fb79a10c720dd85109c316ff7202fb6f5b77861",
    },
];
const KIMI_BUILDS: &[Download] = &[
    Download {
        arch: "aarch64",
        musl: false,
        size: 65040692,
        url: "https://code.kimi.ai/kimi-code/binaries/2.11.1/kimi-code-linux-arm64.tar.gz",
        sha256: "6533bc4d490fe1690f5a62e7991dc35bb2629ce4eff1eafcab40277031a50cc7",
    },
    Download {
        arch: "x86_64",
        musl: false,
        size: 65304907,
        url: "https://code.kimi.ai/kimi-code/binaries/2.11.1/kimi-code-linux-x64.tar.gz",
        sha256: "83369326d54017c16f7abff53b358a79074cc8b9d3a1685613e1e57afded940b",
    },
];

impl SignIn {
    pub fn label(self, w: crate::words::Words) -> &'static str {
        match self {
            Self::Key => w.t("ai.api_key"),
            _ => w.t("ai.login"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_chats_and_additional_accounts_do_not_share_state() {
        let old: Provider = serde_json::from_str("\"Claude\"").unwrap();
        assert_eq!(old, Provider::Claude);
        assert!(!old.own());
        for row in Provider::ALL {
            let other = row.numbered(2).unwrap();
            assert!(other.own());
            assert_ne!(row.folder(), other.folder());
            assert_eq!(
                serde_json::from_value::<Provider>(serde_json::to_value(other).unwrap()).unwrap(),
                other
            );
        }
        for bad in ["Codex-0", "Claude-../", "Unknown", "Grok-65536"] {
            assert!(Provider::try_from(bad.to_string()).is_err());
        }
    }
    #[test]
    fn every_new_program_has_pinned_downloads_for_both_processors() {
        for p in Provider::ALL.into_iter().filter(|p| p.own()) {
            let program = p.program();
            for arch in ["x86_64", "aarch64"] {
                let build = program
                    .builds
                    .iter()
                    .find(|b| b.arch == arch && !b.musl)
                    .unwrap();
                assert!(build.url.starts_with("https://") && build.url.contains(program.version));
                assert!(build.size > 1_000_000);
                assert!(
                    build.sha256.len() == 64 && build.sha256.bytes().all(|c| c.is_ascii_hexdigit())
                );
            }
        }
    }
    #[test]
    fn the_chosen_region_and_plan_determine_the_integration() {
        assert_eq!(
            Provider::Glm.integration(true, false),
            Some("zhipuai-coding-plan")
        );
        assert_eq!(Provider::MiniMax.integration(false, true), Some("minimax"));
        assert_eq!(Provider::DeepSeek.integration(true, true), None);
    }
}
