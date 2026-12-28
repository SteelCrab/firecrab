use super::*;

pub(super) fn option<'a>(v: &'a Value, category: &str) -> Option<&'a Value> {
    list(&v["configOptions"])
        .iter()
        .find(|o| o["category"] == category || o["id"] == category)
}

pub(super) fn choices(option: &Value) -> impl Iterator<Item = &Value> {
    list(&option["options"]).iter().flat_map(|o| {
        if o["options"].is_array() {
            list(&o["options"])
        } else {
            std::slice::from_ref(o)
        }
    })
}

pub(super) fn mode<'a>(v: &'a Value, wanted: &str) -> Option<&'a Value> {
    list(&v["configOptions"]).iter().find(|o| {
        (o["category"] == "mode"
            || o["id"] == "mode"
            || o["id"] == "permissionMode"
            || o["id"] == "permission_mode")
            && choices(o).any(|item| item["value"] == wanted)
    })
}

pub fn models(v: &Value) -> Models {
    let Some(option) = option(v, "model") else {
        return legacy(&v["models"]);
    };
    let levels = option_levels(v);
    choices(option)
        .filter_map(|o| {
            let id = string(&o["value"]).filter(|s| !s.is_empty())?;
            let standard = option["currentValue"] == id;
            Some(Model {
                name: string(&o["name"]).unwrap_or_else(|| id.clone()),
                id,
                standard,
                efforts: if standard { levels.clone() } else { vec![] },
            })
        })
        .collect()
}
fn option_levels(v: &Value) -> Vec<String> {
    option(v, "thought_level")
        .map(|o| choices(o).filter_map(|x| string(&x["value"])).collect())
        .unwrap_or_default()
}
fn legacy(v: &Value) -> Models {
    list(&v["availableModels"])
        .iter()
        .filter_map(|o| {
            let id = string(&o["modelId"])?;
            Some(Model {
                standard: v["currentModelId"] == id,
                name: string(&o["name"]).unwrap_or_else(|| id.clone()),
                id,
                efforts: vec![],
            })
        })
        .collect()
}
