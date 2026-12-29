//! The editable part of a new container. Secret values exist only after Finish.

use std::collections::HashSet;

use crate::guest::podbag::{NewContainer, Port, State};
use crate::images::{self, Place, Recipe, Suggestion, Value};
use crate::words::Words;

use super::{Act, Pages};

pub struct Creation {
    pub(super) new: NewContainer,
    pub(super) secret: Option<(String, super::Secret)>,
    pub(super) pull: bool,
}

#[derive(Default)]
pub struct Fields {
    pub name: String,
    pub ports: Vec<Port>,
    pub data_at: Option<String>,
    pub memory_mib: String,
    pub environment: Vec<(String, String)>,
}

fn positive(text: &str) -> Option<u32> {
    let text = text.trim();
    if !text.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    text.parse().ok().filter(|&n| n > 0)
}

impl Fields {
    pub(crate) fn limit_mib(&self) -> Option<u32> {
        positive(&self.memory_mib)
    }
}

pub struct Draft {
    words: Words,
    names: HashSet<String>,
    ports: HashSet<u16>,
    images: Vec<String>,
    typed: String,
    recipe: Option<Recipe>,
    fields: Fields,
}

impl Pages {
    pub fn draft(&self, vm: &str) -> Draft {
        let mut names = HashSet::new();
        let mut ports = HashSet::new();
        for c in self.containers(vm).known().unwrap_or_default() {
            names.insert(c.name.clone());
            if matches!(c.state, State::Running | State::Paused | State::Starting) {
                ports.extend(
                    c.ports
                        .iter()
                        .flatten()
                        .filter(|p| p.protocol == "tcp")
                        .map(|p| p.outside),
                );
            }
        }
        for v in self.volumes(vm).known().unwrap_or_default() {
            if let Some(name) = v.name.strip_suffix("-data") {
                names.insert(name.into());
            }
        }
        for pending in self.pending(vm).filter(|p| p.error.is_none()) {
            names.insert(pending.key.name.clone());
            ports.extend(
                pending
                    .ports
                    .iter()
                    .filter(|p| p.protocol == "tcp")
                    .map(|p| p.outside),
            );
        }
        let images = self
            .images(vm)
            .known()
            .unwrap_or_default()
            .iter()
            .map(|i| i.name.clone())
            .collect();
        Draft {
            words: self.words,
            names,
            ports,
            images,
            typed: String::new(),
            recipe: None,
            fields: Fields::default(),
        }
    }
}

fn base(image: &str) -> &str {
    match image {
        "nginx" | "httpd" | "caddy" => "web",
        "postgres" | "mysql" | "mariadb" | "mongo" => "db",
        "redis" | "valkey" => "cache",
        _ => image
            .rsplit('/')
            .next()
            .unwrap_or_default()
            .split([':', '@'])
            .next()
            .unwrap_or_default(),
    }
}

impl Draft {
    // Zero keeps a bad port in the draft until the user corrects it.
    pub(crate) fn port(text: &str) -> u16 {
        positive(text)
            .and_then(|n| n.try_into().ok())
            .unwrap_or_default()
    }

    pub fn image(&self) -> &str {
        &self.typed
    }

    pub fn typed(&mut self, text: impl Into<String>) {
        self.typed = text.into();
        let text = self.typed.trim();
        let known = images::known(text);
        let key = known.map_or(text, |k| k.key);
        self.recipe = images::recipe(key);
        let base = base(key);
        let mut name = base.to_owned();
        let mut i = 1;
        while self.names.contains(&name) {
            i += 1;
            name = format!("{base}-{i}");
        }
        self.fields = Fields {
            name,
            ..Fields::default()
        };
        if let Some(recipe) = self.recipe {
            self.fields.memory_mib = recipe.memory_mib.to_string();
            self.fields.data_at = recipe.volume.map(String::from);
            let mut used = self.ports.clone();
            for (inside, mut outside) in std::iter::once((recipe.inside, recipe.outside))
                .chain(recipe.extra_ports.iter().copied())
            {
                while used.contains(&outside) {
                    let Some(next) = outside.checked_add(1) else {
                        break;
                    };
                    outside = next;
                }
                used.insert(outside);
                self.fields.ports.push(Port::tcp(outside, inside));
            }
        }
    }

    pub fn suggestions(&self) -> Vec<Suggestion> {
        images::suggest(
            &self.typed,
            Place::Container,
            &self.images,
            &[self.words.lang.tag()],
        )
    }

    pub fn choose(&mut self, index: usize) -> bool {
        let Some(row) = self.suggestions().into_iter().nth(index) else {
            return false;
        };
        self.typed(row.value);
        true
    }

    pub fn fields(&self) -> &Fields {
        &self.fields
    }

    pub fn fields_mut(&mut self) -> &mut Fields {
        &mut self.fields
    }

    pub fn summed(&self) -> String {
        let words = self.words;
        let Some(recipe) = self.recipe else {
            return words.t("containers.unknown").into();
        };
        let mut line = vec![words.fill("containers.name", &[("name", &self.fields.name)])];
        for port in &self.fields.ports {
            line.push(words.fill("containers.port", &[("port", &port.outside.to_string())]));
        }
        if recipe.env.iter().any(|(key, value)| {
            *value == Value::Secret && !self.fields.environment.iter().any(|(name, _)| name == key)
        }) {
            line.push(words.t("containers.automatic").into());
        }
        if self.fields.data_at.is_some() {
            line.push(words.t("containers.kept").into());
        }
        line.join(" · ")
    }

    pub fn problems(&self) -> Vec<String> {
        let mut errors = vec![];
        let text = self.typed.trim();
        if text.is_empty()
            || text.starts_with('-')
            || text.len() > 200
            || !text
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-:/@[]".contains(&b))
            || (!self.fields.memory_mib.is_empty() && self.fields.limit_mib().is_none())
            || !self
                .fields
                .data_at
                .as_deref()
                .is_none_or(crate::guest::podbag::valid_path)
        {
            errors.push(self.words.t("guest.invalid").into());
        }
        if !crate::host::valid_name(&self.fields.name) {
            errors.push(self.words.t("sandbox.name_letters").into());
        } else if self.names.contains(&self.fields.name) {
            errors.push(self.words.t("sandbox.name_taken").into());
        }
        let mut ports = HashSet::new();
        if self.fields.ports.iter().any(|p| {
            p.inside == 0
                || p.outside == 0
                || (p.protocol == "tcp" && self.ports.contains(&p.outside))
                || !ports.insert((&p.protocol, p.outside))
        }) {
            errors.push(self.words.t("containers.port_taken").into());
        }
        errors
    }

    pub fn finish(self) -> Result<Act, Vec<String>> {
        let problems = self.problems();
        if !problems.is_empty() {
            return Err(problems);
        }
        let memory = self.fields.limit_mib().map(|n| u64::from(n) << 20);
        let mut environment = self.fields.environment;
        let mut secret = None;
        if let Some(recipe) = self.recipe {
            for &(key, value) in recipe.env {
                if environment.iter().any(|(name, _)| name == key) {
                    continue;
                }
                let value = match value {
                    Value::Fixed(value) => value.into(),
                    Value::Secret => {
                        let mut bytes = [0; 20];
                        getrandom::fill(&mut bytes)
                            .map_err(|_| vec![self.words.t("containers.random").to_owned()])?;
                        secret = Some((key.into(), super::Secret(images::secret(bytes))));
                        continue;
                    }
                    Value::Ask => return Err(vec![self.words.t("guest.invalid").into()]),
                };
                environment.push((key.into(), value));
            }
        }
        let text = self.typed.trim();
        let image = images::known(text)
            .filter(|k| text == k.key)
            .map_or(text, |k| k.reference);
        let pull = !self.images.iter().any(|i| i == image);
        let new = NewContainer {
            name: self.fields.name,
            image: image.into(),
            ports: self.fields.ports,
            data_at: self.fields.data_at,
            memory,
            args: self
                .recipe
                .into_iter()
                .flat_map(|r| r.args.iter().copied())
                .map(String::from)
                .collect(),
            environment,
            ..NewContainer::default()
        };
        Ok(Act::Create(Creation { new, secret, pull }))
    }
}
