//! Everything that stays the same from one look at the sandboxes to the next.

use serde_json::{Value, json};

use crate::create::{CPUS, DISKS, MEMORY, Size, UBUNTU};
use crate::distro::{Distro, Logo};
use crate::guide::Page;
use crate::host::Keep;
use crate::tips::Face;
use crate::words::{Words, label};
use crate::{images, nav};

pub(super) fn index(w: Words) -> String {
    let attribute = |text: &str| {
        text.replace('&', "&amp;")
            .replace('"', "&quot;")
            .replace('<', "&lt;")
    };
    // Even a tab without a key needs to say how to open the app.
    include_str!("../../assets/web/index.html")
        .replace("LANG", w.lang.tag())
        .replace(
            "<!-- scene symbols -->",
            include_str!("../../assets/web/scene.svg"),
        )
        .replace("DIRECTION", if w.lang.rtl() { "rtl" } else { "ltr" })
        .replace("CLOSED", &attribute(w.t("web.closed_title")))
        .replace("AGAIN", &attribute(w.t("web.closed_text")))
}

pub(super) fn words(w: Words) -> Value {
    let mut logos = json!({});
    for logo in Logo::ALL {
        let distro = Distro::of(logo.key());
        logos[logo.key()] = json!({
            "outline": logo.outline(),
            "light": format!("#{:06x}", distro.color(false)),
            "dark": format!("#{:06x}", distro.color(true)),
        });
    }
    for key in images::all().iter().map(|item| item.logo).chain(["app"]) {
        if logos.get(key).is_none()
            && let Some(outline) = images::logo(key)
        {
            logos[key] = json!({
                "outline": outline,
                "light": format!("#{:06x}", images::color(key,false)),
                "dark": format!("#{:06x}", images::color(key,true)),
            });
        }
    }
    let mut icons = Vec::new();
    let lines = crate::identity::LINES
        .iter()
        .map(|(id, _)| crate::identity::Art::Line(id));
    let brands = crate::identity::LOGOS
        .iter()
        .map(|id| crate::identity::Art::Logo(id));
    let drawing = |art: &crate::identity::Art| {
        let color = |ground| format!("#{:06x}", art.color(ground));
        let path = match art {
            crate::identity::Art::Logo(key) if logos.get(*key).is_some() => None,
            _ => art.path(),
        };
        json!({
            "value":art.value(),"path":path,
            "light":color(0xffffff),"dark":color(0x1d1c19),"card":color(0x24231d),
            "selected":color(0xe6e4dc),"selectedDark":color(0x3a382f),
        })
    };
    for art in lines.chain(brands) {
        let mut item = drawing(&art);
        item["name"] = art.name(w).into();
        icons.push(item);
    }
    let mut programs = json!({});
    for key in crate::identity::program::SHELF
        .iter()
        .map(|choice| choice.logo.as_str())
        .chain(["window", "box"])
    {
        programs[key] = drawing(&crate::identity::program::art(key));
    }
    let mut sizes = Vec::new();
    for (i, size) in Size::ALL.into_iter().enumerate() {
        let (name, text) = w.size(i);
        sizes.push(json!({
            "name": name, "text": text, "facts": w.size_facts(size),
            "cpu": size.cpus(), "memory": size.memory_gb(), "disk": size.disk_gb(),
            "cpus": w.cpus(size.cpus()),
        }));
    }
    let pages = [Page::Welcome, Page::Sandbox, Page::Size, Page::Places];
    let faces = [Face::Window, Face::Terminal, Face::Browser];
    let mut running = json!({});
    for form in ["zero", "one", "two", "few", "many", "other"] {
        running[form] = json!(w.fill(
            "command.running",
            &[("time", w.unit_pattern("unit.seconds", form))]
        ));
    }
    let mut words = json!({
        "lang": w.lang.tag(), "dir": if w.lang.rtl() { "rtl" } else { "ltr" },
        "languageTitle": w.language_title(), "languageName": w.lang.name(), "system": w.system_now(),
        "languages": crate::lang::Lang::available().map(|lang| (lang.tag(),lang.name())).collect::<Vec<_>>(),
        "closed": w.t("web.closed_title"), "again": w.t("web.closed_text"),
        "CPU": w.t("field.cpu"), "gb": DISKS.into_iter().chain(MEMORY).map(|n| (n.to_string(), w.gb(n).into())).collect::<serde_json::Map<String, Value>>(),
        "logos": logos, "icons":icons, "programs":programs, "sizes": sizes, "medium": Size::MEDIUM,
        "cpus": CPUS, "memory": MEMORY, "disks": DISKS,
        "ubuntu": UBUNTU,
        "pages": pages.map(|page| w.page(page, Face::Browser, true)),
        "withoutFolders": w.page(Page::Sandbox, Face::Browser, false),
        "faces": faces.map(|face| w.face(face, Face::Browser)),
        "keep": ([Keep::Computer, Keep::Sandbox].map(|side| w.keep(side))),
        "taken": w.name_problem("", true), "invalid": w.name_problem("", false),
        "tabs": w.t("web.sandboxes"),
        "folder": w.t("folder.one"),
        "busy": w.t("web.busy"),
        "output": w.t("command.output"),
        "copyError": w.t("copy.failed"),
        "running":running, "locale":w.lang.tag(),
        "changed": w.t("web.changed"),
    });
    let labels = [
        ("NEW", label::NEW),
        ("CREATE", label::CREATE),
        ("NAME", label::NAME),
        ("LINUX", label::LINUX),
        ("FIND_MORE", "sandbox.find_more"),
        ("NETWORK", label::NETWORK),
        ("MEMORY", label::MEMORY),
        ("DISK", label::DISK),
        ("LOADING", label::LOADING),
        ("START_SERVICE", label::START_SERVICE),
        ("TURN_ON", label::TURN_ON),
        ("TURNING_ON", "power.turning_on"),
        ("TURN_OFF", label::TURN_OFF),
        ("TERMINAL", label::TERMINAL),
        ("ON_AND_TERMINAL", label::ON_AND_TERMINAL),
        ("DELETE_SANDBOX", label::DELETE_SANDBOX),
        ("STOP_DELETE_MENU", label::STOP_DELETE_MENU),
        ("STOP_DELETE", label::STOP_DELETE),
        ("DELETE", label::DELETE),
        ("MORE", label::MORE),
        ("FOLDERS", label::FOLDERS),
        ("CONNECT_FOLDER", label::CONNECT_FOLDER),
        ("CHOOSE_FOLDER", label::CHOOSE_FOLDER),
        ("CONNECT", label::CONNECT),
        ("DISCONNECT", label::DISCONNECT),
        ("TERMINAL_HERE", label::TERMINAL_HERE),
        ("ON_AND_TERMINAL_HERE", label::ON_AND_TERMINAL_HERE),
        ("RESOLVE", label::RESOLVE),
        ("KEEP", label::KEEP),
        ("KEEPING", label::KEEPING),
        ("ABOUT_FOLDERS", label::ABOUT_FOLDERS),
        ("CANCEL", label::CANCEL),
        ("MENU", label::MENU),
        ("SHOW_GUIDE", label::SHOW_GUIDE),
        ("SHOW_TIP", label::SHOW_TIP),
        ("TIPS_AT_START", label::TIPS_AT_START),
        ("START_GUIDE", label::START_GUIDE),
        ("SKIP", label::SKIP),
        ("BACK", label::BACK),
        ("NEXT", label::NEXT),
        ("CREATE_SANDBOX", label::CREATE_SANDBOX),
        ("BEGIN", label::BEGIN),
        ("RECOMMENDED", label::RECOMMENDED),
        ("TIP", label::TIP),
        ("TIP_BEFORE", label::TIP_BEFORE),
        ("TIP_AFTER", label::TIP_AFTER),
        ("SHOW_AT_START", label::SHOW_AT_START),
        ("ALL_COMMANDS", label::ALL_COMMANDS),
        ("COMMANDS", label::COMMANDS),
        ("FIND_COMMAND", label::FIND_COMMAND),
        ("FOUND", label::FOUND),
        ("NOT_FOUND", label::NOT_FOUND),
        ("RUN", label::RUN),
        ("RUN_AGAIN", label::RUN_AGAIN),
        ("STOP", label::STOP),
        ("RUN_IN_TERMINAL", label::RUN_IN_TERMINAL),
        ("COPY", label::COPY),
        ("COPY_RESULT", label::COPY_RESULT),
        ("OUTPUT_REMOVED", label::OUTPUT_REMOVED),
        ("NO_CHOICES", label::NO_CHOICES),
        ("TRY_AGAIN", label::TRY_AGAIN),
        ("KEEP_RUNNING", label::KEEP_RUNNING),
        ("QUIT", label::QUIT),
        ("CLOSE", label::CLOSE),
        ("CLOSE_TAB", "command.close_tab"),
        ("DEMO", "demo.title"),
        ("QUIT_TITLE", "quit.title"),
    ];
    for (key, text) in labels {
        words[key] = w.of(text).into();
    }
    words["edge"] = json!({
        "min": nav::WIDTH_MIN, "max": nav::WIDTH_MAX, "start": nav::WIDTH_DEFAULT,
        "collapse": nav::COLLAPSE, "expand": nav::EXPAND, "step": nav::STEP,
        "page": nav::PAGE_MIN, "window": nav::WINDOW_MIN, "strip": 52, "phone": 560,
    });
    words["films"] = super::scene::data(w, None);
    words["text"] = super::text::labels(w);
    words
}
