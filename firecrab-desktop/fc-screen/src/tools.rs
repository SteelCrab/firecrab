use std::time::Duration;

use serde_json::{Value, json};

use crate::picture::{Point, scaled};

pub const LIMIT: usize = 2000;
pub const NAMES: [&str; 9] = [
    "look", "click", "drag", "type", "key", "scroll", "open", "windows", "wait",
];

pub fn list() -> Value {
    let integer = |low: i32, high: i32| json!({"type":"integer","minimum":low,"maximum":high});
    let x = integer(0, 1279);
    let y = integer(0, 799);
    let pair = json!({"type":"array","items":integer(0,1279),"minItems":2,"maxItems":2});
    let mut tools = vec![];
    let mut add = |name: &str, description: &str, properties: Value, required: &[&str]| {
        tools.push(json!({"name":name,"description":description,"inputSchema":{"type":"object","properties":properties,"required":required,"additionalProperties":false}}));
    };
    add(
        "look",
        "See the screen and focused window. Use picture coordinates for actions.",
        json!({}),
        &[],
    );
    add(
        "click",
        "Click a point.",
        json!({"x":x,"y":y,"button":{"enum":["left","middle","right"],"type":"string"},"count":integer(1,3)}),
        &["x", "y"],
    );
    add(
        "drag",
        "Drag with the left button.",
        json!({"from":pair,"to":pair}),
        &["from", "to"],
    );
    add(
        "type",
        "Type text into the focused field.",
        json!({"text":{"type":"string","maxLength":LIMIT}}),
        &["text"],
    );
    add(
        "key",
        "Press a key or shortcut, such as Return or ctrl+l.",
        json!({"keys":{"type":"string","maxLength":64}}),
        &["keys"],
    );
    add(
        "scroll",
        "Scroll in wheel steps. Positive values move right and down.",
        json!({"x":x,"y":y,"dx":integer(-100,100),"dy":integer(-100,100)}),
        &["x", "y", "dx", "dy"],
    );
    add(
        "open",
        "Open an app by its id (the desktop file name, such as org.gnome.Nautilus), a program, or an HTTP or HTTPS address. This is the way to open apps on the screen: it needs no swaymsg, runuser or sudo.",
        json!({"what":{"type":"string","maxLength":4096}}),
        &["what"],
    );
    add(
        "windows",
        "List the windows with their id, app, title and whether they are seen, or show or close one by its id. This is the way to switch between apps: it needs no swaymsg.",
        json!({"show":{"type":"integer","minimum":1},"close":{"type":"integer","minimum":1}}),
        &[],
    );
    add(
        "wait",
        "Wait for up to ten seconds.",
        json!({"seconds":{"type":"number","minimum":0,"maximum":10}}),
        &["seconds"],
    );
    json!({"tools":tools})
}

pub enum Input {
    Move(Point),
    Button(u32, bool),
    Scroll(i32, i32),
    Key(u32, bool),
    Text(String),
    Open(String),
    Window(u64, bool),
    Size(Point),
}

pub enum Step {
    Input(Input),
    Pause(Duration),
}

pub fn button(name: &str) -> Result<u32, &'static str> {
    match name {
        "left" => Ok(0x110),
        "right" => Ok(0x111),
        "middle" => Ok(0x112),
        _ => Err("Use left, middle or right."),
    }
}

pub fn key(name: &str) -> Result<u32, &'static str> {
    Ok(match name.to_ascii_lowercase().as_str() {
        "ctrl" | "control" => 0xffe3,
        "alt" => 0xffe9,
        "shift" => 0xffe1,
        "super" | "meta" => 0xffeb,
        "tab" => 0xff09,
        "enter" | "return" => 0xff0d,
        "space" => 32,
        "esc" | "escape" => 0xff1b,
        "backspace" => 0xff08,
        "delete" => 0xffff,
        "home" => 0xff50,
        "end" => 0xff57,
        "left" => 0xff51,
        "up" => 0xff52,
        "right" => 0xff53,
        "down" => 0xff54,
        "pageup" | "page_up" => 0xff55,
        "pagedown" | "page_down" => 0xff56,
        "insert" => 0xff63,
        "plus" => 43,
        s if s.len() == 1 && s.as_bytes()[0].is_ascii_graphic() => u32::from(s.as_bytes()[0]),
        s if let Some(Ok(n @ 1..=12)) = s.strip_prefix('f').map(str::parse::<u32>) => 0xffbd + n,
        _ => {
            return Err(
                "Use a letter, digit, punctuation, F1–F12, a navigation key, Return, Escape, Tab, Space, BackSpace or Delete, with ctrl, alt, super or shift.",
            );
        }
    })
}

pub fn text(s: &str) -> Result<(), &'static str> {
    if s.chars().count() > LIMIT || s.contains('\0') {
        Err("Use at most 2,000 characters without NUL.")
    } else {
        Ok(())
    }
}

pub fn address(what: &str) -> bool {
    ["https://", "http://"].iter().any(|p| {
        what.strip_prefix(p)
            .is_some_and(|s| !s.is_empty() && !s.starts_with('/'))
    })
}

pub fn program(what: &str) -> bool {
    !what.is_empty()
        && what.len() <= 4096
        && !what.contains(|c: char| c.is_control() || c.is_whitespace())
        && (address(what)
            || ((what.as_bytes()[0].is_ascii_alphanumeric() || what.starts_with('/'))
                && what
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"._+-/".contains(&c))))
}

pub fn parse(name: &str, a: &Value, size: Point) -> Result<Vec<Step>, &'static str> {
    use self::Input::*;
    use Step::*;
    let (w, h) = scaled(size);
    let point = |x: &Value, y: &Value| -> Result<Point, &'static str> {
        let bad = "Use integer coordinates inside the last picture.";
        let (x, y) = (x.as_u64().ok_or(bad)?, y.as_u64().ok_or(bad)?);
        if x >= u64::from(w) || y >= u64::from(h) {
            return Err(bad);
        }
        Ok((
            (x * u64::from(size.0) / u64::from(w)) as u16,
            (y * u64::from(size.1) / u64::from(h)) as u16,
        ))
    };
    let string = |k: &str| a[k].as_str().ok_or("Supply the required string.");
    let mut steps = vec![];
    let allowed: &[&str] = match name {
        "look" => &[],
        "click" => {
            let p = point(&a["x"], &a["y"])?;
            let b = button(if a.get("button").is_some() {
                string("button")?
            } else {
                "left"
            })?;
            let count = a
                .get("count")
                .map_or(Some(1), Value::as_u64)
                .filter(|n| (1..=3).contains(n))
                .ok_or("Click one to three times.")?;
            steps.push(Input(Move(p)));
            for _ in 0..count {
                steps.extend([Input(Button(b, true)), Input(Button(b, false))]);
            }
            &["x", "y", "button", "count"]
        }
        "drag" => {
            let pair = |p: &Value| {
                if p.as_array().is_none_or(|v| v.len() != 2) {
                    return Err("Supply two points as [x,y].");
                }
                point(&p[0], &p[1])
            };
            let (x, y) = pair(&a["from"])?;
            let (u, v) = pair(&a["to"])?;
            steps.extend([Input(Move((x, y))), Input(Button(0x110, true))]);
            for i in 1..=12 {
                steps.push(Pause(Duration::from_millis(8)));
                steps.push(Input(Move((
                    (x * (12 - i) + u * i) / 12,
                    (y * (12 - i) + v * i) / 12,
                ))));
            }
            steps.push(Input(Button(0x110, false)));
            &["from", "to"]
        }
        "scroll" => {
            let delta = |k: &str| {
                a[k].as_i64()
                    .filter(|d| (-100..=100).contains(d))
                    .map(|n| n as i32)
                    .ok_or("Use -100 to 100 wheel steps.")
            };
            steps.extend([
                Input(Move(point(&a["x"], &a["y"])?)),
                Input(Scroll(delta("dx")?, delta("dy")?)),
            ]);
            &["x", "y", "dx", "dy"]
        }
        "type" => {
            let s = string("text")?;
            text(s)?;
            steps.push(Input(Text(s.into())));
            &["text"]
        }
        "key" => {
            let s = string("keys")?;
            if s.len() > 64 || s.split('+').count() > 5 {
                return Err("Use at most four modifiers and one key.");
            }
            let keys = s.split('+').map(key).collect::<Result<Vec<_>, _>>()?;
            for &k in &keys {
                steps.push(Input(Key(k, true)));
            }
            for &k in keys.iter().rev() {
                steps.push(Input(Key(k, false)));
            }
            &["keys"]
        }
        "open" => {
            let what = string("what")?;
            if !program(what) {
                return Err("Use an app id, a program name or an http:// or https:// address.");
            }
            steps.push(Input(Open(what.into())));
            &["what"]
        }
        "windows" => {
            if a.get("show").is_some() && a.get("close").is_some() {
                return Err("Choose show or close.");
            }
            for k in ["show", "close"] {
                if let Some(id) = a.get(k) {
                    steps.push(Input(Window(
                        id.as_u64()
                            .filter(|id| *id > 0)
                            .ok_or("Use a positive window id.")?,
                        k == "close",
                    )));
                }
            }
            &["show", "close"]
        }
        "wait" => {
            let s = a["seconds"]
                .as_f64()
                .filter(|n| (0.0..=10.0).contains(n))
                .ok_or("Wait between 0 and 10 seconds.")?;
            steps.push(Pause(Duration::from_secs_f64(s)));
            &["seconds"]
        }
        _ => return Err("Unknown tool."),
    };
    if a.as_object()
        .is_none_or(|o| o.keys().any(|k| !allowed.contains(&k.as_str())))
    {
        return Err("Use only the arguments listed for this tool.");
    }
    Ok(steps)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn invalid_actions_never_partly_run() {
        for (tool, args) in [
            ("look", json!({"extra":true})),
            ("click", json!({"x":1280,"y":0})),
            ("drag", json!({"from":[1,1],"to":[-1,0]})),
            ("type", json!({"text":"한".repeat(2001)})),
            ("wait", json!({"seconds":10.1})),
            ("open", json!({"what":"sh -c foo"})),
            ("key", json!({"keys":"ctrl+unknown"})),
            ("windows", json!({"close":1,"show":2})),
        ] {
            assert!(parse(tool, &args, (1280, 800)).is_err(), "{tool}");
        }
        assert!(parse("type", &json!({"text":"한".repeat(2000)}), (1280, 800)).is_ok());
        for schema in list()["tools"].as_array().unwrap() {
            assert_eq!(schema["inputSchema"]["additionalProperties"], false);
        }
    }
}
