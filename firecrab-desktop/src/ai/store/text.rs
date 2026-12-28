use super::*;
use regex::Regex;
use std::sync::LazyLock;

pub fn mask(text: &str) -> String {
    static PATTERN: LazyLock<Result<Regex, regex::Error>> = LazyLock::new(|| {
        Regex::new(concat!(
            r"(?s:-----BEGIN [^-\r\n]*PRIVATE KEY[^-\r\n]*-----.*?(?:-----END [^-\r\n]*PRIVATE KEY[^-\r\n]*-----|\z))",
            r"|\b(?:sk-|gh[pso]_|github_pat_|AKIA|ASIA|glpat-|xox[a-z]-|[sr]k_live_|npm_|AIza|hf_)[a-zA-Z0-9_.-]+\b",
            r"|\beyJ[\w=-]+\.[\w=-]+\.[\w=-]+\b",
            r"|(?i:\b[a-z][a-z0-9+.-]*://[^\s/:@]*:[^\s/@]+@)",
            r"|[\w.+%-]+@[\w.-]+\.[\w-]+",
            r#"|\b(?:(?i:[\w.-]*(?:password|passwd|secret|token|(?:api|private)[_-]?key)[\w.-]*|authorization|(?:device|login)[_ -]?code)["']?[ \t]*[=:][ \t]*(?i:bearer[ \t]+)?|(?i:bearer|(?:device|login)[_ -]?code)[ \t]+|[A-Z_][A-Z0-9_]*=)(?:"[^"\r\n]*"|'[^'\r\n]*'|[^\s,;&]+)"#,
            r"|(?i:\b(?:codex login|claude auth login)\b[^\r\n]*)",
        ))
    });
    match PATTERN.as_ref() {
        Ok(re) => re.replace_all(text, "[redacted]").into_owned(),
        Err(_) => String::new(),
    }
}

fn clean(text: &mut String) {
    *text = mask(text);
}

pub(super) fn head(h: &mut Head) {
    clean(&mut h.title);
    clean(&mut h.last);
    if let Phase::Ended(EndOf::Failed(why)) = &mut h.phase {
        clean(why);
    }
}

pub(super) fn item(item: &mut Item) {
    match item {
        Item::Person(s) | Item::Agent(s) | Item::Thought(s) => clean(&mut s.text),
        Item::Step(step) => {
            clean(&mut step.output.text);
            step.output.limit(Tail::LIMIT);
            what(&mut step.what);
        }
        Item::Ask(ask) => what(&mut ask.what),
        Item::Note(Note::Program(s)) => clean(s),
        Item::Plan(lines) => {
            for l in lines {
                clean(&mut l.text);
            }
        }
        Item::Note(_) => {}
    }
}

fn what(what: &mut What) {
    match what {
        What::Command { line, .. } | What::CommandTitle { title: line, .. } => clean(line),
        What::Grant {
            folders, reason, ..
        } => {
            for folder in folders {
                clean(folder);
            }
            clean(reason);
        }
        What::Files(files) => {
            for change in files {
                clean(&mut change.diff.text);
                clean(&mut change.path);
            }
            what.limit_diffs();
        }
        What::Question(queries) => {
            queries.retain(|q| !q.secret);
            for q in queries {
                clean(&mut q.head);
                clean(&mut q.text);
                for (label, desc) in &mut q.options {
                    clean(label);
                    clean(desc);
                }
            }
        }
        What::Plan(s) | What::Fetch(s) | What::Search(s) => clean(s),
        What::Tool { server, name } => {
            clean(server);
            clean(name);
        }
        What::Container { name, act, .. } => {
            clean(name);
            clean(act);
        }
        What::App { .. } | What::Screen(_) | What::Setup(_) => {}
    }
}
