use podbag_ui::ui::Ui;

use crate::lang::Lang;

#[derive(Default)]
pub(super) struct Fonts {
    language: Option<Lang>,
    #[cfg(target_os = "linux")]
    pending: Option<std::sync::mpsc::Receiver<Vec<std::path::PathBuf>>>,
}

impl Fonts {
    pub(super) fn apply(&mut self, ui: &mut Ui, lang: Lang) {
        if ui.p.text.fonts.db().is_empty() {
            return;
        }
        #[cfg(target_os = "linux")]
        let loaded = self.linux(ui);
        #[cfg(not(target_os = "linux"))]
        let loaded = false;
        if self.language == Some(lang) && !loaded {
            return;
        }
        #[cfg(target_os = "macos")]
        mac(ui, self.language, lang);
        #[cfg(windows)]
        if self.language.is_none() {
            windows(ui);
        }
        self.language = Some(lang);
        let tag = match lang {
            Lang::ZhHans => "zh-CN",
            Lang::ZhHant => "zh-TW",
            _ => lang.tag(),
        };
        // Changing the locale also clears layouts made before the fonts arrived.
        ui.p.text.set_language("und");
        ui.p.text.set_language(tag);
    }

    #[cfg(target_os = "linux")]
    fn linux(&mut self, ui: &mut Ui) -> bool {
        use std::path::PathBuf;
        use std::process::Command;
        use std::sync::mpsc::{TryRecvError, channel};
        use std::time::{Duration, Instant};

        if self.language.is_none() {
            let (send, receive) = channel();
            self.pending = Some(receive);
            std::thread::spawn(move || {
                let mut paths = Vec::new();
                for tag in ["ar", "hi", "th", "zh-tw"] {
                    let Ok(output) = Command::new("fc-match")
                        .args(["-f", "%{file}", &format!(":lang={tag}")])
                        .output()
                    else {
                        continue;
                    };
                    let path = PathBuf::from(String::from_utf8_lossy(&output.stdout).as_ref());
                    if output.status.success() && path.is_file() && !paths.contains(&path) {
                        paths.push(path);
                    }
                }
                let _ = send.send(paths);
            });
        }
        let Some(pending) = &self.pending else {
            return false;
        };
        match pending.try_recv() {
            Ok(paths) => {
                self.pending = None;
                for path in paths {
                    let _ = ui.p.text.fonts.db_mut().load_font_file(path);
                }
                true
            }
            Err(TryRecvError::Empty) => {
                ui.repaint_at(Instant::now() + Duration::from_millis(50));
                false
            }
            Err(TryRecvError::Disconnected) => {
                self.pending = None;
                false
            }
        }
    }
}

#[cfg(windows)]
fn windows(ui: &mut Ui) {
    let Some(root) = std::env::var_os("WINDIR") else {
        return;
    };
    let Ok(files) = std::fs::read_dir(std::path::Path::new(&root).join("Fonts")) else {
        return;
    };
    for file in files.flatten() {
        let name = file.file_name().to_string_lossy().to_ascii_lowercase();
        if name.starts_with("nirmala")
            || name.starts_with("msjh")
            || name.starts_with("yugothr")
            || (name.starts_with("leela") && name.contains("ui"))
        {
            let _ = ui.p.text.fonts.db_mut().load_font_file(file.path());
        }
    }
}

#[cfg(target_os = "macos")]
fn mac(ui: &mut Ui, previous: Option<Lang>, lang: Lang) {
    let dir = std::path::Path::new("/System/Library/Fonts");
    let db = ui.p.text.fonts.db_mut();
    if previous.is_none() {
        // The language picker includes each language's native name.
        for name in [
            "SFArabic.ttf",
            "SFIndia.ttc",
            "Supplemental/Thonburi.ttc",
            "STHeiti Medium.ttc",
        ] {
            let _ = db.load_font_file(dir.join(name));
        }
        if let Ok(files) = std::fs::read_dir(dir) {
            for file in files.flatten() {
                let name = file.file_name().to_string_lossy().into_owned();
                if name.contains('角') && (name.ends_with("W4.ttc") || name.ends_with("W5.ttc")) {
                    let _ = db.load_font_file(file.path());
                }
            }
        }
    }
    let chinese = |lang| matches!(lang, Lang::ZhHans | Lang::ZhHant);
    if !chinese(lang) && !previous.is_some_and(chinese) {
        return;
    }
    // The toolkit looks up this family for both scripts and requires an exact weight.
    const FAMILY: &str = "Hiragino Sans GB";
    let family = if lang == Lang::ZhHant {
        "Heiti TC"
    } else {
        "Heiti SC"
    };
    let heiti = db
        .faces()
        .find(|face| face.families.iter().any(|(name, _)| name == family))
        .cloned();
    if heiti.is_none() && !previous.is_some_and(chinese) {
        return;
    }
    let old: Vec<_> = db
        .faces()
        .filter(|face| face.families.iter().any(|(name, _)| name.contains(FAMILY)))
        .map(|face| face.id)
        .collect();
    for id in old {
        db.remove_face(id);
    }
    if let Some(face) = heiti.filter(|_| chinese(lang)) {
        for weight in [400, 500, 600] {
            let mut alias = face.clone();
            alias.weight.0 = weight;
            alias.families[0].0 = FAMILY.into();
            db.push_face_info(alias);
        }
    } else {
        let _ = db.load_font_file(dir.join("Hiragino Sans GB.ttc"));
    }
}
