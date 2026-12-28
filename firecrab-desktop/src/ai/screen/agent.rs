use super::{PROGRAM, Point};
use crate::ai::{Reach, Rights, Rule, What, mask, wire};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub fn claude(mut program: String, rights: Rights) -> String {
    if rights[Reach::Screen] != Rule::Block {
        let config =
            json!({"mcpServers":{"screen":{"command":PROGRAM,"args":["mcp"],"timeout":60000}}});
        program.push_str(" --mcp-config ");
        program.push_str(&wire::quote(&config.to_string()));
    }
    program
}

pub fn codex(params: &mut Value, rights: Rights) {
    let mode = match rights[Reach::Screen] {
        Rule::Block => return,
        Rule::Ask => "prompt",
        Rule::Allow => "approve",
    };
    let mut server = json!({
        "command":PROGRAM,"args":["mcp"],"tool_timeout_sec":60,
        "default_tools_approval_mode":mode
    });
    if rights[Reach::Screen] == Rule::Ask {
        server["tools"] =
            json!({"look":{"approval_mode":"approve"},"wait":{"approval_mode":"approve"}});
    } else if rights[Reach::Command] == Rule::Block {
        server["tools"] = json!({"open":{"approval_mode":"prompt"}});
    }
    params["config"]["mcp_servers"]["screen"] = server;
}

// The first four variants also occur in saved histories.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ScreenAct {
    See,
    Click,
    Type,
    Scroll,
    Action(#[serde(deserialize_with = "read_action")] ScreenAction),
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScreenAction {
    pub name: String,
    pub point: Option<Point>,
    pub to: Option<Point>,
    pub text: String,
    pub title: String,
    pub reading: bool,
}

crate::ai::model::private_debug!(ScreenAct, ScreenAction);

fn read_action<'de, D: serde::Deserializer<'de>>(data: D) -> Result<ScreenAction, D::Error> {
    let mut action = ScreenAction::deserialize(data)?;
    if action.name == "windows" && !action.reading {
        action.name = "windows_show".into();
    }
    Ok(action)
}

#[derive(Serialize)]
pub(crate) struct WindowTarget {
    id: Option<u64>,
    title: String,
}

#[cfg(feature = "window")]
impl WindowTarget {
    pub fn find(&self, windows: &[super::WindowRow]) -> Option<u64> {
        let mut matches = windows.iter().filter(|w| match self.id {
            Some(id) => w.id == id,
            None => w.title == self.title,
        });
        let window = matches.next()?;
        (matches.next().is_none() && !window.focused).then_some(window.id)
    }
}

impl ScreenAct {
    pub(crate) fn window(&self) -> Option<WindowTarget> {
        let Self::Action(action) = self else {
            return None;
        };
        match action.name.as_str() {
            "windows_close" => None,
            "windows_show" => Some(WindowTarget {
                id: Some(action.text.parse().ok()?),
                title: String::new(),
            }),
            _ if !action.title.is_empty() && action.title != "••••" => Some(WindowTarget {
                id: None,
                title: action.title.chars().take(60).collect(),
            }),
            _ => None,
        }
    }

    pub(crate) fn program(&self) -> bool {
        matches!(self, Self::Action(a) if a.name=="open" && !a.text.starts_with("https://") && !a.text.starts_with("http://"))
    }

    pub fn reading(&self) -> bool {
        matches!(self, Self::See) || matches!(self,Self::Action(a) if a.reading)
    }
}

fn point(x: &Value, y: &Value) -> Option<Point> {
    let x = u16::try_from(x.as_u64()?).ok()?;
    let y = u16::try_from(y.as_u64()?).ok()?;
    (x < 1920 && y < 1200).then_some((x, y))
}

fn short(s: &str) -> String {
    let looks_private = s.split_whitespace().any(|word| {
        let has_number = word.bytes().any(|c| c.is_ascii_digit());
        (word.len() >= 16 && has_number && word.bytes().any(|c| c.is_ascii_alphabetic()))
            || (word.len() >= 8 && has_number && word.bytes().any(|c| c.is_ascii_punctuation()))
            || (word.len() >= 4 && word.bytes().all(|c| c.is_ascii_digit()))
    });
    if looks_private || mask(s) != s {
        "••••".into()
    } else {
        s.chars().filter(|c| !c.is_control()).take(80).collect()
    }
}

pub fn tool(name: &str, args: &Value, metadata: &Value) -> What {
    let name = match name {
        "windows" if args.get("close").is_some() => "windows_close",
        "windows" if args.get("show").is_some() => "windows_show",
        _ => name,
    };
    let text = match name {
        "windows_show" | "windows_close" => args[&name["windows_".len()..]]
            .as_u64()
            .map(|id| id.to_string())
            .unwrap_or_default(),
        "type" if metadata["sensitive"] != false => "••••".into(),
        "type" => short(args["text"].as_str().unwrap_or_default()),
        "key" => short(args["keys"].as_str().unwrap_or_default()),
        "open" => short(
            args["what"]
                .as_str()
                .unwrap_or_default()
                .split(['?', '#'])
                .next()
                .unwrap_or_default(),
        ),
        _ => String::new(),
    };
    let pair = |p: &Value| point(&p[0], &p[1]);
    let reading = matches!(name, "look" | "wait" | "windows");
    What::Screen(ScreenAct::Action(ScreenAction {
        name: name.chars().take(32).collect(),
        point: point(&args["x"], &args["y"]).or_else(|| pair(&args["from"])),
        to: pair(&args["to"]),
        title: crate::guest::shell::clean(&short(metadata["title"].as_str().unwrap_or_default())),
        text,
        reading,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai::Preset;

    #[test]
    fn window_steps_keep_the_operation_and_the_window_id_in_saved_chats() {
        for (args, name, id, reading) in [
            (json!({}), "windows", "", true),
            (json!({"show":17}), "windows_show", "17", false),
            (json!({"close":42}), "windows_close", "42", false),
        ] {
            let What::Screen(ScreenAct::Action(a)) = tool("windows", &args, &Value::Null) else {
                panic!()
            };
            assert_eq!(
                (a.name.as_str(), a.text.as_str(), a.reading),
                (name, id, reading)
            );
            let mut saved = serde_json::to_value(What::Screen(ScreenAct::Action(a))).unwrap();
            if !reading {
                saved["Screen"]["Action"]["name"] = json!("windows");
            }
            let What::Screen(ScreenAct::Action(old)) = serde_json::from_value(saved).unwrap()
            else {
                panic!()
            };
            assert_eq!(old.name, if reading { "windows" } else { "windows_show" });
            assert_eq!(old.text, id);
        }
    }

    #[test]
    fn blocked_agents_start_without_the_screen_server() {
        for rule in [Rule::Allow, Rule::Ask, Rule::Block] {
            let mut rights = Preset::Ask.rights();
            rights[Reach::Screen] = rule;
            let mut params = json!({});
            codex(&mut params, rights);
            let program = claude("claude --strict-mcp-config".into(), rights);
            assert_eq!(program.contains(" --mcp-config "), rule != Rule::Block);
            assert!(!program.contains("--no-session-persistence"));
            assert!(params.get("ephemeral").is_none());
            if rule != Rule::Block {
                let tools = &params["config"]["mcp_servers"]["screen"]["tools"];
                let mode =
                    &params["config"]["mcp_servers"]["screen"]["default_tools_approval_mode"];
                if rule == Rule::Ask {
                    assert_eq!(mode, "prompt");
                    assert_eq!(tools["look"]["approval_mode"], "approve");
                    assert_eq!(tools["wait"]["approval_mode"], "approve");
                } else {
                    assert_eq!(mode, "approve");
                    assert!(tools.is_null());
                }
                assert!(tools.get("windows").is_none());
            }
            assert_eq!(
                params["config"]["mcp_servers"]["screen"]["command"] == PROGRAM,
                rule != Rule::Block
            );
        }
    }

    #[test]
    fn unknown_and_sensitive_fields_are_never_copied_into_a_step() {
        for meta in [Value::Null, json!({"sensitive":true})] {
            let What::Screen(ScreenAct::Action(step)) =
                tool("type", &json!({"text":"example"}), &meta)
            else {
                panic!()
            };
            assert!(step.text == "••••");
        }
        let safe = json!({"sensitive":false,"title":"Field"});
        let long = "문장".repeat(80);
        let What::Screen(ScreenAct::Action(step)) = tool("type", &json!({"text":long}), &safe)
        else {
            panic!()
        };
        assert_eq!(step.text.chars().count(), 80);
        assert_eq!(step.title, "Field");
        assert!(matches!(tool("wait",&json!({}),&safe),What::Screen(act) if act.reading()));
        assert!(matches!(tool("look",&json!({}),&safe),What::Screen(act) if act.reading()));
    }
}

#[cfg(test)]
mod drivers {
    use super::*;
    use crate::ai::{Event, Out, claude::Claude, codex::Codex};

    fn check(out: Out) {
        let Some(Event::Step(step)) = out.events.first() else {
            panic!()
        };
        let What::Screen(ScreenAct::Action(action)) = &step.what else {
            panic!()
        };
        assert_eq!(step.reach, Reach::Screen);
        assert!(action.text == "••••");
        assert!(step.output.text.is_empty());
        assert!(
            out.events
                .iter()
                .all(|v| !matches!(v, Event::StepTail { .. } | Event::StepOutput { .. }))
        );
        assert!(!serde_json::to_string(step).unwrap().contains("ignored"));
    }

    #[test]
    fn both_providers_resume_the_saved_session_with_or_without_the_screen() {
        for rule in [Rule::Block, Rule::Ask, Rule::Allow] {
            let mut rights = Rights::default();
            rights[Reach::Screen] = rule;
            let mut codex = Codex::new(rights, "/", Some("old".into()));
            let start = codex.line(&json!({"id":1,"result":{}}));
            assert_eq!(start.send[1]["method"], "thread/resume");
            assert_eq!(start.send[1]["params"]["threadId"], "old");
            let a = codex.line(&json!({"id":2,"result":{"thread":{"id":"saved"}}}));
            let mut claude = Claude::new("saved".into(), rights);
            let b = claude.line(&json!({"type":"control_response","response":{
                "request_id":"init","subtype":"success",
                "response":{"hooks_applied":true,"hook_on_failure_supported":true}
            }}));
            for response in [a, b] {
                let Some(Event::Ready { session, .. }) = response.events.first() else {
                    panic!()
                };
                assert_eq!(session.as_deref(), Some("saved"));
            }
        }
    }

    #[test]
    fn the_two_providers_keep_the_action_and_discard_the_picture() {
        let mut codex = Codex::new(Rights::default(), "/", None);
        let input = json!({"text":"ignored"});
        let result = json!({"content":[{"type":"image","data":"ignored"}],"structuredContent":{"title":"Field","sensitive":true}});
        let item = json!({"type":"mcpToolCall","id":"s","server":"screen","tool":"type","arguments":input,"result":result,"aggregatedOutput":"ignored"});
        check(codex.line(&json!({"method":"item/completed","params":{"item":item}})));
        let mut claude = Claude::new("s".into(), Rights::default());
        check(claude.line(&json!({"type":"assistant","message":{"content":[{"type":"tool_use","id":"s","name":"mcp__screen__type","input":input}]}})));
        check(claude.line(&json!({"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"s","content":result["content"]}]},"tool_use_result":result})));
    }
}
