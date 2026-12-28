use super::*;

impl Desk {
    pub fn local_addresses(&self) -> Vec<&'static str> {
        if self.host.is_none() {
            return vec![];
        }
        setup::local::suggestions()
    }

    pub fn rejected_key(&self, vm: &str, p: Provider) -> bool {
        self.rejected.contains(&(vm.to_owned(), p))
    }
    pub fn account_usage(&self, vm: &str, p: Provider) -> Option<&Usage> {
        self.allowances.get(&(vm.to_owned(), p)).or_else(|| {
            self.chats(vm)
                .iter()
                .filter(|h| h.provider == p)
                .filter_map(|h| self.shown(&h.chat)?.usage.as_ref())
                .find(|u| !u.limits.is_empty())
        })
    }
    pub fn accounts(&mut self, vm: &str) -> View<Vec<Agent>> {
        self.list_accounts(vm, true)
    }

    pub(crate) fn account_rows(&mut self, vm: &str) -> View<Vec<Agent>> {
        self.list_accounts(vm, false)
    }

    fn list_accounts(&mut self, vm: &str, refresh: bool) -> View<Vec<Agent>> {
        let mut rows = match self.agents(vm) {
            View::Ready(rows) => rows,
            other => return other,
        };
        for provider in Provider::ALL {
            if !rows.iter().any(|a| a.provider.first() == provider) {
                rows.push(Agent {
                    provider,
                    known: SystemTime::now(),
                    state: Availability::Missing,
                    email: None,
                    path: None,
                });
            }
        }
        for a in &rows {
            if matches!(a.state, Availability::Ready(_)) && !self.rejected_key(vm, a.provider) {
                let key = (vm.to_owned(), a.provider);
                let stale = refresh
                    && a.provider.program().engine == Engine::Acp
                    && self
                        .fetched
                        .get(&key)
                        .is_some_and(|at| at.elapsed() >= Duration::from_secs(600));
                self.request_models(vm, a.provider, stale);
            }
        }
        rows.sort_by_key(|a| {
            (
                !matches!(a.state, Availability::Ready(_)),
                Provider::ALL.iter().position(|p| *p == a.provider.first()),
                a.provider.number(),
            )
        });
        View::Ready(rows)
    }

    pub fn groups(&mut self, vm: &str) -> Vec<(Agent, Models)> {
        let View::Ready(agents) = self.account_rows(vm) else {
            return vec![];
        };
        agents
            .into_iter()
            .filter(|a| matches!(a.state, Availability::Ready(_)))
            .filter_map(|a| {
                if self.rejected_key(vm, a.provider) {
                    return None;
                }
                match self.models(vm, a.provider) {
                    View::Ready(models) => Some((a, models)),
                    View::Failed(_) => Some((a, vec![])),
                    _ => None,
                }
            })
            .collect()
    }

    pub fn another(&mut self, vm: &str, p: Provider) -> Option<Provider> {
        let View::Ready(agents) = self.agents.get_mut(vm)? else {
            return None;
        };
        let mut agent = agents
            .iter()
            .find(|a| a.provider == p && matches!(a.state, Availability::Ready(_)))?
            .clone();
        let next = agents
            .iter()
            .filter(|a| a.provider.first() == p.first())
            .map(|a| a.provider.number())
            .max()?
            .checked_add(1)?;
        let provider = p.numbered(next)?;
        agent.provider = provider;
        agent.state = Availability::NoLogin;
        agent.email = None;
        agents.push(agent);
        Some(provider)
    }

    pub fn preview_model(&mut self, vm: &str, p: Provider, model: &str) {
        if p.program().engine != Engine::Acp || !self.on(vm) {
            return;
        }
        let key = (vm.to_string(), p);
        let Some(View::Ready(models)) = self.models.get(&key) else {
            return;
        };
        if !models.iter().any(|m| m.id == model && !m.standard) {
            return;
        }
        if let Some(host) = &self.host {
            if self.reading.get(&key).is_some_and(|r| !r.preview) {
                return;
            }
            let (send, replies) = mpsc::channel();
            let job = setup::models::preview(host.clone(), vm.into(), p, model.into(), send);
            self.reading.insert(
                key,
                ModelRead {
                    job,
                    replies,
                    preview: true,
                },
            );
        }
    }

    pub fn select_model(
        &mut self,
        id: &ChatId,
        model: Option<String>,
        effort: Option<String>,
    ) -> Vec<News> {
        let Some(chat) = self.open.get_mut(id) else {
            return vec![];
        };
        if chat.talk.shown().phase.running() || chat.talk.shown().following.is_some() {
            return vec![];
        }
        chat.driver = None;
        let vm = chat.vm.clone();
        if let Some(name) = model.as_deref()
            && let Some(head) = self.chats(&vm).iter().find(|h| h.chat == *id)
        {
            self.preview_model(&vm, head.provider, name);
        }
        self.act(id, |t| {
            t.select(model, effort);
            vec![]
        })
    }

    pub fn refresh_models(&mut self, vm: &str, p: Provider) {
        self.request_models(vm, p, true);
    }

    pub fn models_failed(&self, vm: &str, p: Provider) -> bool {
        matches!(self.models.get(&(vm.to_owned(), p)), Some(View::Failed(_)))
    }

    pub(super) fn request_models(&mut self, vm: &str, p: Provider, refresh: bool) {
        let key = (vm.to_owned(), p);
        if !self.on(vm)
            || self.rejected.contains(&key)
            || self.reading.contains_key(&key)
            || (!refresh && self.fetched.contains_key(&key) && self.models.contains_key(&key))
        {
            return;
        }
        let Some(host) = &self.host else {
            if refresh && self.models_failed(vm, p) {
                self.models.remove(&key);
            }
            return;
        };
        if p.own()
            && !matches!(self.agents.get(vm),Some(View::Ready(rows)) if rows.iter().any(|a|a.provider==p && matches!(a.state,Availability::Ready(_))))
        {
            return;
        }
        self.fetched.insert(key.clone(), Instant::now());
        if !matches!(self.models.get(&key), Some(View::Ready(_))) {
            self.models.insert(key.clone(), View::Loading);
        }
        // Replacing or cancelling this read drops its receiver, including queued results.
        let (send, replies) = mpsc::channel();
        let job = setup::spawn(host.clone(), vm.into(), setup::Task::Models(p), send);
        self.reading.insert(
            key,
            ModelRead {
                job,
                replies,
                preview: false,
            },
        );
    }

    pub(super) fn model_replies(&mut self) -> bool {
        let mut messages = vec![];
        self.reading.retain(|_, read| {
            let running = !read.job.finished();
            messages.extend(read.replies.try_iter().map(|m| (read.preview, m)));
            running
        });
        let changed = !messages.is_empty();
        for (preview, message) in messages {
            if preview
                && let Msg::Models {
                    vm,
                    provider,
                    models,
                } = message
            {
                self.learn_models((vm, provider), models);
            } else {
                self.apply(message);
            }
        }
        changed
    }

    pub(super) fn learn_models(&mut self, key: (String, Provider), added: Models) {
        if !self.on(&key.0) || added.is_empty() {
            return;
        }
        let view = self.models.entry(key).or_default();
        if !matches!(view, View::Ready(_)) {
            *view = View::Ready(vec![]);
        }
        let View::Ready(known) = view else { return };
        for mut new in added {
            if let Some(old) = known.iter_mut().find(|m| m.id == new.id) {
                if old.efforts.is_empty() {
                    old.efforts = new.efforts;
                }
                if old.name.is_empty() || old.name == old.id {
                    old.name = new.name;
                }
            } else {
                new.standard = false;
                known.push(new);
            }
        }
    }

    pub fn code_state(&self, vm: &str, p: Provider) -> Option<CodeState> {
        self.codes.get(&(vm.to_owned(), p)).copied()
    }

    pub fn busy_signing_in(&self, vm: &str, p: Provider) -> bool {
        self.tasks
            .contains_key(&(vm.to_owned(), setup::Task::Login(p)))
            || self.logins.contains_key(&(vm.to_owned(), p))
            || self
                .examples
                .get(&(vm.to_owned(), p))
                .is_some_and(sample::Pending::signing_in)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn choosing_a_different_model_keeps_the_chat_and_its_session() {
        let mut d = Desk::sample(false);
        d.start("1", NewChat::new(Provider::Claude, "one"));
        let id = d.chats("1")[0].chat.clone();
        d.event(
            &id,
            Event::Ready {
                session: Some("saved".into()),
                model: None,
                effort: None,
            },
        );
        d.event(&id, Event::End(EndOf::Done));
        d.select_model(&id, Some("next".into()), None);
        assert_eq!(d.chats("1")[0].model.as_deref(), Some("next"));
        assert_eq!(d.chats("1")[0].session.as_deref(), Some("saved"));
    }
    #[test]
    fn a_second_account_starts_unsigned_without_copying_the_first_login() {
        let mut d = Desk::sample(false);
        d.agents("1");
        let p = d.another("1", Provider::Codex).unwrap();
        let View::Ready(agents) = d.accounts("1") else {
            panic!()
        };
        assert_eq!(p.number(), 2);
        assert!(
            agents
                .iter()
                .any(|a| a.provider == p && a.email.is_none() && a.state == Availability::NoLogin)
        );
        assert!(d.groups("1").iter().all(|(a, _)| a.provider != p));
    }
}
