use super::*;

pub(super) struct Overview {
    pub vm: Option<String>,
    pub seen: Instant,
    pub editing: bool,
}

impl Inside {
    pub(in crate::web) fn usage(&self, session: &Session) -> Value {
        let mut visible = self.overview.values().filter(|v| !v.editing).peekable();
        if visible.peek().is_none() {
            return Value::Null;
        }
        let all = visible.clone().any(|v| v.vm.is_none());
        let mut vms = serde_json::Map::new();
        for vm in session.snapshot().into_iter().flat_map(|s| &s.vms) {
            let details = visible.clone().any(|v| v.vm.as_ref() == Some(&vm.id));
            if details || all {
                let mut readings = session.vm_usage(vm);
                if !details {
                    readings[0].line.clear();
                }
                vms.insert(vm.id.clone(), json!(readings));
            }
        }
        json!({"count":session.usage_count(), "host":all.then(||session.host_usage()), "vms":vms})
    }
}
