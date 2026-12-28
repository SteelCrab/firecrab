use super::{State, lock};
use crate::identity::{Art, Target};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use std::sync::Mutex;
use std::time::Instant;

fn target(state: &State, key: &str) -> Option<Target> {
    let session = &state.session;
    if let Some(vm) = key.strip_prefix("vm:") {
        return session.vm(vm).map(Target::sandbox);
    }
    if let Some(pair) = key.strip_prefix("container:") {
        let (id, name) = pair.split_once('/')?;
        session.vm(id)?;
        let row = session.inside.containers(id).known()?.iter().find(|c| {
            if c.name.is_empty() {
                c.id == name
            } else {
                c.name == name
            }
        })?;
        return Some(Target::container(id, name, &row.image));
    }
    let id = key.strip_prefix("net:")?.trim();
    if id.is_empty() {
        return None;
    }
    let known = session
        .commands
        .tables
        .get("network list")
        .and_then(|v| v.as_ref().ok())
        .is_some_and(|table| table.items.iter().any(|row| row.choice.value == id))
        || state
            .choices
            .as_ref()
            .and_then(|c| c.as_ref().ok())
            .is_some_and(|c| c.networks.iter().any(|net| net.id == id))
        || session.knows_network(id)
        || session.snapshot()?.vms.iter().any(|vm| {
            session
                .inside
                .networks(&vm.id)
                .known()
                .is_some_and(|nets| nets.iter().any(|net| net.id == id))
        });
    known.then(|| Target::network(id))
}

pub(super) fn change(
    state: &Mutex<State>,
    query: &str,
    body: &[u8],
    png: bool,
    until: Instant,
) -> Result<Value, u16> {
    let mut fields = url::form_urlencoded::parse(query.as_bytes());
    let Some((name, key)) = fields.next() else {
        return Err(400);
    };
    if name != "target" || fields.next().is_some() {
        return Err(400);
    }
    let art = if png {
        match Art::png(body) {
            Ok(art) => Some(art),
            Err(error) => return Ok(json!({"error":error})),
        }
    } else {
        let choice: Value = serde_json::from_slice(body).map_err(|_| 400u16)?;
        match choice.get("value") {
            Some(Value::Null) => None,
            Some(Value::String(value)) => Some(Art::named(value).ok_or(400u16)?),
            _ => return Err(400),
        }
    };
    let mut state = lock(state);
    if Instant::now() >= until {
        return Err(503);
    }
    let target = target(&state, &key).ok_or(404u16)?;
    if state.hints.store_mut().set_icon(&target, art).is_err() {
        return Ok(json!({"error":"settings.save_failed"}));
    }
    state.publish();
    Ok(json!({}))
}

pub(super) fn picture(state: &Mutex<State>, hash: &str) -> Result<Value, u16> {
    let state = lock(state);
    let bytes = state.hints.icons().picture(hash).ok_or(404u16)?;
    Ok(json!({"data":format!("data:image/png;base64,{}",STANDARD.encode(bytes))}))
}
