use std::io::{self, BufRead, Read, Write};

use serde_json::{Value, json};

use crate::tools::{self, NAMES};

pub const REQUEST: usize = 128 * 1024;

pub fn error(message: &str) -> Value {
    json!({"isError":true,"content":[{"type":"text","text":message}]})
}

fn reply(
    view_only: bool,
    line: &[u8],
    call: &mut impl FnMut(Value) -> io::Result<Value>,
) -> Option<Value> {
    let parsed = serde_json::from_slice::<Value>(line);
    let id = parsed
        .as_ref()
        .ok()
        .and_then(|v| v.get("id"))
        .cloned()
        .unwrap_or(Value::Null);
    let fail = |code: i32, message: &str| {
        Some(json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message}}))
    };
    let Ok(request) = parsed else {
        return fail(-32700, "Parse error");
    };
    if request["jsonrpc"] != "2.0"
        || !request["method"].is_string()
        || !(id.is_null() || id.is_string() || id.is_number())
    {
        return fail(-32600, "Invalid Request");
    }
    request.get("id")?;
    let params = &request["params"];
    let result = match request["method"].as_str()? {
        "initialize" => {
            let version = params["protocolVersion"]
                .as_str()
                .filter(|v| matches!(*v, "2024-11-05" | "2025-03-26" | "2025-06-18"))
                .unwrap_or("2025-11-25");
            json!({"protocolVersion":version,"capabilities":{"tools":{}},"serverInfo":{"name":"fc-screen","version":env!("CARGO_PKG_VERSION")}})
        }
        "ping" => json!({}),
        "tools/list" => {
            let mut result = tools::list();
            if view_only && let Some(tools) = result["tools"].as_array_mut() {
                tools.retain(|t| matches!(t["name"].as_str(), Some("look" | "wait" | "windows")));
                for tool in tools.iter_mut().filter(|t| t["name"] == "windows") {
                    tool["inputSchema"]["properties"] = json!({});
                    tool["description"] = json!("List windows and the focused window.");
                }
            }
            result
        }
        "tools/call" => {
            if !params["name"].as_str().is_some_and(|n| NAMES.contains(&n)) {
                return fail(-32602, "Unknown tool");
            }
            if view_only
                && !match params["name"].as_str() {
                    Some("look" | "wait") => true,
                    Some("windows") => params
                        .get("arguments")
                        .is_none_or(|v| v.as_object().is_some_and(|o| o.is_empty())),
                    _ => false,
                }
            {
                return fail(-32602, "Read-only screen");
            }
            call(json!({"name":params["name"],"arguments":params.get("arguments").cloned().unwrap_or_else(||json!({}))}))
                .unwrap_or_else(|_|error("The screen connection was lost. Open the screen again."))
        }
        _ => return fail(-32601, "Method not found"),
    };
    Some(json!({"jsonrpc":"2.0","id":id,"result":result}))
}

pub fn run(
    view_only: bool,
    mut from: impl BufRead,
    mut to: impl Write,
    mut call: impl FnMut(Value) -> io::Result<Value>,
) -> io::Result<()> {
    let mut line = Vec::new();
    loop {
        line.clear();
        let n = from
            .by_ref()
            .take(REQUEST as u64 + 1)
            .read_until(b'\n', &mut line)?;
        if n == 0 {
            return Ok(());
        }
        if n > REQUEST || !line.ends_with(b"\n") {
            return Err(io::ErrorKind::InvalidData.into());
        }
        if let Some(answer) = reply(view_only, &line, &mut call) {
            serde_json::to_writer(&mut to, &answer)?;
            to.write_all(b"\n")?;
            to.flush()?;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_read_only_connection_cannot_call_unlisted_tools_or_close_windows_by_id() {
        let request = |method: &str, params: Value| {
            let bytes = serde_json::to_vec(
                &json!({"jsonrpc":"2.0","id":1,"method":method,"params":params}),
            )
            .unwrap();
            reply(true, &bytes, &mut |_| panic!()).unwrap()
        };
        assert_eq!(
            request("tools/list", json!({}))["result"]["tools"]
                .as_array()
                .unwrap()
                .len(),
            3
        );
        for (name, args) in [
            ("open", json!({})),
            ("click", json!({})),
            ("windows", json!({"close":1})),
            ("windows", json!({"show":1})),
        ] {
            assert_eq!(
                request("tools/call", json!({"name":name,"arguments":args}))["error"]["code"],
                -32602
            );
        }
    }

    #[test]
    fn discovery_immediately_falls_back_without_starting_a_screen() {
        let mut bytes = vec![];
        let requests = [
            json!({"jsonrpc":"2.0","method":"server/discover","id":"probe"}),
            json!({"jsonrpc":"2.0","method":"initialize","id":2,"params":{"protocolVersion":"2025-03-26"}}),
            json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
        ].map(|v|format!("{v}\n")).concat();
        run(false, requests.as_bytes(), &mut bytes, |_| panic!()).unwrap();
        let replies = bytes
            .split(|c| *c == 10)
            .filter(|s| !s.is_empty())
            .map(|s| serde_json::from_slice::<Value>(s).unwrap())
            .collect::<Vec<_>>();
        assert_eq!(replies.len(), 2);
        assert_eq!(replies[0]["error"]["code"], -32601);
        assert_eq!(replies[1]["result"]["protocolVersion"], "2025-03-26");
    }

    #[test]
    fn malformed_and_huge_requests_never_reach_the_compositor() {
        for bytes in [&vec![b'a'; REQUEST + 1][..], b"{"] {
            assert!(run(false, bytes, io::sink(), |_| panic!()).is_err());
        }
        assert_eq!(
            reply(false, b"{", &mut |_| panic!()).unwrap()["error"]["code"],
            -32700
        );
    }
}
