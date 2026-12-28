use super::*;
use crate::scene::Scene;

impl Desktop {
    pub(super) fn ssh_picture_case(&mut self, case: &str) {
        self.open_group("ssh");
        let uid = "1".to_owned();
        if case != "off" && case != "empty" && case != "error" && case != "disabled" {
            self.session.ssh_act(Act::On("id_ed25519".into()));
        }
        if ["ready", "connected", "delete", "denied", "busy", "many"].contains(&case) {
            self.session.ssh_act(Act::Make(uid.clone()));
        }
        if ["connected", "delete", "many"].contains(&case) {
            self.session.ssh_act(Act::Check(uid.clone()));
        }
        let state = &mut self.session.ssh;
        match case {
            "empty" => state.data.keys.clear(),
            "delete" => self.dialog = Some(Dialog::DeleteSshKey(uid)),
            "disabled" => {
                state.data.keys[0].problem = Some("changed".into());
                state.data.keys[1].problem = Some("invalid".into());
                for vm in &mut state.data.sandboxes {
                    vm.state = "off".into();
                }
            }
            "busy" => state.busy = Some(Act::Check(uid)),
            "denied" => {
                if let Some(key) = &mut state.data.sandboxes[0].github {
                    key.result = Some("denied".into());
                }
                state.error = Some(("3".into(), "ssh.network"));
            }
            "error" => state.error = Some(("id_ed25519".into(), "ssh.config")),
            "overview" => self.nav.open_sandbox(&uid),
            _ => {}
        }
        let usage = case.starts_with("use");
        let mut movie = scene::Card::new(
            Scene::new(if usage { "use/ssh" } else { "guide/ssh" }).expect("film"),
            Scene::new(if usage { "guide/ssh" } else { "use/ssh" }),
            &self.preferences,
        );
        movie.folded = matches!(case, "many" | "disabled" | "error" | "delete");
        movie.reduced = true;
        let step = case
            .chars()
            .last()
            .and_then(|c| c.to_digit(10))
            .unwrap_or(3);
        movie.player.seek((step - 1) as usize);
        self.ssh.film = Some(movie);
    }
}
