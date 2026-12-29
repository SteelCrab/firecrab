//! The two layouts of clap's long help, with or without help beside each name.

use std::collections::HashMap;
use std::thread;

use super::{Catalog, Choice, Command, Field, Group, Kind, NAMES, Value, option};

#[derive(Default)]
struct Page {
    about: String,
    usage: String,
    children: Vec<(String, String)>,
    fields: Vec<Field>,
    error: Option<String>,
}

impl Catalog {
    /// Help saved with one `##### firecrab …` heading per page.
    pub fn from_pages(system: &str, pages: &str) -> Result<Self, String> {
        let pages: HashMap<_, _> = pages
            .split("##### firecrab")
            .filter_map(|page| page.split_once('\n'))
            .map(|(path, body)| (path.trim(), body))
            .collect();
        Self::read(system, |path| {
            pages
                .get(path)
                .map(|p| p.to_string())
                .ok_or_else(|| format!("firecrab {path} --help"))
        })
    }

    pub fn read(
        system: &str,
        read: impl Fn(&str) -> Result<String, String> + Sync,
    ) -> Result<Self, String> {
        let root = parse(&read("")?)?;
        let mut pending: Vec<_> = root
            .children
            .iter()
            .filter(|(name, _)| {
                NAMES
                    .groups
                    .iter()
                    .any(|section| section.commands.contains(name))
            })
            .cloned()
            .collect();
        let mut pages = HashMap::new();
        while !pending.is_empty() {
            let batch = std::mem::take(&mut pending);
            let read_page = |(path, about): &(String, String)| {
                let page = read(path)
                    .and_then(|text| parse(&text))
                    .unwrap_or_else(|error| Page {
                        about: about.clone(),
                        error: Some(error),
                        ..Page::default()
                    });
                (path.clone(), page)
            };
            thread::scope(|scope| {
                let workers: Vec<_> = batch
                    .chunks(batch.len().div_ceil(4))
                    .map(|chunk| scope.spawn(|| chunk.iter().map(read_page).collect::<Vec<_>>()))
                    .collect();
                for worker in workers {
                    for (path, page) in worker.join().expect("help reader stopped") {
                        for (child, about) in &page.children {
                            pending.push((format!("{path} {child}"), about.clone()));
                        }
                        pages.insert(path, page);
                    }
                }
            });
        }
        let mut catalog = Self::default();
        for section in &NAMES.groups {
            let mut group = Group {
                key: &section.key,
                name: &section.title,
                about: &section.about,
                commands: Vec::new(),
            };
            for (name, _) in &root.children {
                if section.commands.contains(name) {
                    add(&mut group, system, name, &mut pages);
                }
            }
            if !group.commands.is_empty() {
                catalog.groups.push(group);
            }
        }
        let folder = catalog.group("folder").is_some();
        catalog.configure(
            crate::host::Abilities {
                folder,
                ..Default::default()
            },
            false,
        );
        Ok(catalog)
    }
}

fn add(group: &mut Group, system: &str, path: &str, pages: &mut HashMap<String, Page>) {
    let Some(mut page) = pages.remove(path) else {
        return;
    };
    let children = std::mem::take(&mut page.children);
    if children.is_empty() || !page.usage.contains("<COMMAND>") {
        group.commands.push(command(system, group.key, path, page));
    }
    for (child, _) in children {
        add(group, system, &format!("{path} {child}"), pages);
    }
}

fn command(system: &str, group: &'static str, path: &str, mut page: Page) -> Command {
    let local = format!("{system}:{path}");
    let title = NAMES
        .commands
        .iter()
        .find(|t| t.path == local)
        .or_else(|| NAMES.commands.iter().find(|t| t.path == path));
    let kind = title.map(|t| t.kind).unwrap_or_default();
    let alone = NAMES
        .alone
        .iter()
        .any(|word| path.split(' ').next() == Some(word));
    let mut yes = false;
    page.fields.retain(|f| match f.name.as_str() {
        "--host" | "--api" => !alone,
        "--yes" if kind != Kind::Terminal && path != "ssh-key github" => {
            yes = path == "folder add";
            false
        }
        _ => true,
    });
    let (mut required, mut one_of) = requirements(&page.usage);
    // Only `--list` goes without an image. "image import-status" shows the same list.
    if path == "image import" && page.fields.iter().any(|f| f.name == "--list") {
        page.fields.retain(|f| f.name != "--list");
        for field in page.fields.iter_mut().filter(|f| f.name == "[REFERENCE]") {
            field.name = "<REFERENCE>".into();
            field.placeholder = field.name.clone();
            required.push(field.name.clone());
        }
    }
    if path == "vm update" {
        // The help also contains a choice inside the internet value.
        for group in &mut one_of {
            group.retain(|name| page.fields.iter().any(|f| f.name == *name));
        }
    }
    // clap omits reciprocal required_unless_present options from Usage.
    if matches!(path, "schedule create" | "schedule update")
        && one_of.is_empty()
        && ["--at", "--cron"]
            .iter()
            .all(|name| page.fields.iter().any(|f| f.name == *name))
    {
        one_of.push(vec!["--at".into(), "--cron".into()]);
    }
    for field in &mut page.fields {
        field.required = required.contains(&field.name);
        if let Some(entry) = option(path, &field.name) {
            field.title = Some(&entry.title);
            field.help = entry.help.as_deref();
            field.kind = entry.kind;
            field.required |= entry.required;
        }
    }
    let rank = |f: &Field| match f.name.as_str() {
        _ if f.argument() => 0,
        _ if f.required || one_of.iter().flatten().any(|name| name == &f.name) => 1,
        "--json" => 3,
        "--host" => 4,
        "--api" => 5,
        _ => 2,
    };
    page.fields.sort_by_key(rank);
    let last = if page.fields.first().is_some_and(|f| rank(f) <= 1) {
        1
    } else {
        2
    };
    let first = page.fields.partition_point(|f| rank(f) <= last);
    Command {
        path: path.into(),
        group,
        kind,
        alone,
        one_of,
        first,
        yes,
        fields: page.fields,
        error: page.error,
        title: title.map(|t| t.title.as_str()),
        about: title.map(|t| t.about.as_str()),
        raw_about: page.about,
        warning: title.and_then(|t| t.warning.as_deref()),
        linux: system == "linux",
        macos: system == "macos",
        extra_warning: None,
        save_files: false,
    }
}

fn requirements(usage: &str) -> (Vec<String>, Vec<Vec<String>>) {
    let mut required = Vec::new();
    let mut groups = Vec::new();
    let mut depth = 0;
    let mut start = 0;
    for (i, ch) in usage.char_indices() {
        match ch {
            '<' | '[' => {
                if depth == 0 {
                    start = i;
                }
                depth += 1;
            }
            '>' | ']' if depth > 0 => {
                depth -= 1;
                if depth == 0 && usage[start..].starts_with('<') {
                    let name = &usage[start + 1..i];
                    if name.contains('|') {
                        groups.push(
                            name.split('|')
                                .filter_map(|part| part.split_whitespace().next().map(String::from))
                                .collect(),
                        );
                    } else if !usage[..start]
                        .split_whitespace()
                        .next_back()
                        .is_some_and(|word| word.starts_with('-'))
                    {
                        required.push(usage[start..=i].into());
                    }
                }
            }
            '-' if depth == 0 && usage[..i].ends_with(char::is_whitespace) => {
                if let Some(name) = usage[i..].split_whitespace().next() {
                    required.push(name.into());
                }
            }
            _ => {}
        }
    }
    (required, groups)
}

fn parse(text: &str) -> Result<Page, String> {
    let Some((about, rest)) = text.split_once("Usage:") else {
        return Err(text.trim().into());
    };
    let mut page = Page {
        about: clean(about.trim()),
        usage: rest.lines().next().unwrap_or_default().trim().into(),
        ..Page::default()
    };
    let mut section = "";
    let mut lines = rest.lines().peekable();
    while let Some(line) = lines.next() {
        if !line.starts_with(' ') {
            if !line.is_empty() {
                section = line.trim_end();
            }
            continue;
        }
        let indent = line.len() - line.trim_start().len();
        if !matches!(section, "Commands:" | "Arguments:" | "Options:") || line.trim().is_empty() {
            continue;
        }
        let mut entry = line.trim().to_owned();
        while let Some(next) = lines.next_if(|next| {
            let depth = next.len() - next.trim_start().len();
            // A long option without a short name is indented four more spaces.
            let option = section == "Options:" && depth == 6 && next.trim_start().starts_with("--");
            next.trim().is_empty() || (depth > indent && !option)
        }) {
            entry.push('\n');
            entry.push_str(next.trim());
        }
        let (first, rest) = word(&entry);
        if section == "Commands:" {
            if first != "help" && !first.starts_with('-') {
                page.children.push((first.into(), clean(rest)));
            }
            continue;
        }
        if let Some(field) = field(first, rest) {
            page.fields.push(field);
        }
    }
    Ok(page)
}

fn word(text: &str) -> (&str, &str) {
    text.split_once(char::is_whitespace)
        .map(|(first, rest)| (first, rest.trim()))
        .unwrap_or((text, ""))
}

fn take(text: &mut String, prefix: &str) -> Option<String> {
    let start = text.find(prefix)?;
    let from = start + prefix.len();
    let end = from + text[from..].find(']')?;
    let value = text[from..end].trim().to_owned();
    text.replace_range(start..=end, "");
    Some(value)
}

fn clean(text: &str) -> String {
    let mut text = text.to_owned();
    for prefix in ["[alias:", "[aliases:", "[short alias:", "[short aliases:"] {
        while take(&mut text, prefix).is_some() {}
    }
    text.trim().to_owned()
}

fn field(first: &str, rest: &str) -> Option<Field> {
    let mut short = None;
    let (name, mut help) = if let Some(s) = first.strip_suffix(',') {
        short = Some(s.to_owned());
        word(rest)
    } else {
        (first, rest)
    };
    let argument = !name.starts_with('-');
    let mut placeholder = "";
    if argument {
        placeholder = name.trim_end_matches("...");
    } else if help.starts_with('<') || help.starts_with("[<") {
        (placeholder, help) = word(help);
    } else if matches!(name, "--version" | "--help" | "-h" | "-V") {
        return None;
    }
    let mut help = clean(help);
    let default = take(&mut help, "[default:");
    let mut choices = Vec::new();
    if let Some(values) = take(&mut help, "[possible values:") {
        for value in values.split(',').map(str::trim) {
            choices.push(Choice {
                name: value.into(),
                value: value.into(),
                detail: String::new(),
            });
        }
    }
    if let Some((description, values)) = help.split_once("Possible values:") {
        for line in values.lines().map(str::trim) {
            if let Some(pair) = line.strip_prefix("- ") {
                let (value, detail) = pair.split_once(':').unwrap_or((pair, ""));
                choices.push(Choice {
                    name: value.into(),
                    value: value.into(),
                    detail: detail.trim().into(),
                });
            } else if !line.is_empty()
                && let Some(choice) = choices.last_mut()
            {
                choice.detail.push(' ');
                choice.detail.push_str(line);
            }
        }
        help = description.into();
    }
    let kind = if placeholder.is_empty() {
        Value::Flag
    } else if name.ends_with("...") {
        Value::List
    } else if !choices.is_empty() {
        Value::Choice
    } else {
        Value::Text
    };
    Some(Field {
        name: name.trim_end_matches("...").into(),
        short,
        placeholder: placeholder.into(),
        raw_help: help.trim().into(),
        kind,
        default,
        choices,
        ..Field::default()
    })
}
