use std::collections::BTreeSet;

use sha2::{Digest, Sha256};

use super::act::{LEDGER, checked};
use super::*;
use crate::guest::shell::{Limit, Place, Shell, nonce};

const OPEN: &str = r#"set -eu
unset DOCKER_HOST DOCKER_CONTEXT
export PODBAG_COMPOSE_PROVIDER=native LC_ALL=C
file=$1 project=$2
cd "$(dirname "$file")"
compose() { podbag compose -f "$file" -p "$project" "$@"; }
compose config -q
"#;

const LIST: &str = r#"compose ps -a --format '{{.ID}}'
"#;

impl<S: Shell> Guest<S> {
    pub(super) fn compose_plan(
        &self,
        vm: &Place,
        p: &Compose,
        rows: &Snapshot,
        plan: &mut Plan,
        down: bool,
        limit: Limit,
    ) -> Result<(), Error> {
        let word = nonce()?;
        let mut script = format!("{OPEN}sha256sum <\"$file\"\n{LIST}");
        if !down {
            script.push_str("printf '%s\\n' \"$3\"\ncompose config --services\n");
        }
        let output = checked(
            self.shell
                .run(vm, &script, &[&p.file, &p.name, &word], limit)?,
            &[],
        )?;
        let text = std::str::from_utf8(&output).map_err(|_| Error::Incomplete)?;
        let mut lines = text.lines();
        let hash = lines
            .next()
            .and_then(|s| s.split_ascii_whitespace().next())
            .ok_or(Error::Incomplete)?;
        if hash.len() != 64 || !hash.bytes().all(|c| c.is_ascii_hexdigit()) {
            return Err(Error::Incomplete);
        }
        let current = lines
            .by_ref()
            .take_while(|s| *s != word)
            .collect::<BTreeSet<_>>();
        let members = rows
            .containers
            .iter()
            .filter(|c| c.project.as_ref() == Some(&p.name))
            .map(|c| c.id.as_str())
            .collect::<BTreeSet<_>>();
        // Native down ignores orphans. A partial down can then fail at the network.
        if !current.is_subset(&members) || (down && current != members) {
            return Err(Error::Incomplete);
        }
        if !down {
            for service in lines {
                if !plan::name(service) {
                    return Err(Error::Incomplete);
                }
                let member = rows.containers.iter().find(|c| {
                    current.contains(c.id.as_str()) && c.service.as_deref() == Some(service)
                });
                if let Some(member) = member {
                    // Native Compose defaults a build without an image to project-service.
                    let tag = format!("{}-{}", p.name, service.to_ascii_lowercase());
                    plan.kept.push(Kept {
                        name: member.name.clone(),
                        rebuild: (plan::reference(&member.image) == plan::reference(&tag))
                            .then(|| service.into()),
                    });
                } else {
                    plan.comes.push(service.into());
                }
            }
            if plan.kept.len() != current.len() || plan.kept.is_empty() && plan.comes.is_empty() {
                return Err(Error::Incomplete);
            }
        }
        let stamp = format!(
            "{} {hash} {current:?} {:?} {:?}",
            plan.print, plan.comes, plan.kept
        );
        plan.print = format!("{:x}", Sha256::digest(stamp));
        Ok(())
    }

    pub(super) fn compose(&self, vm: &Place, p: &Compose, up: bool) -> Result<(), Error> {
        let change = if up {
            r#"previous=$(compose ps -a --format '{{.ID}}')
compose up -d --build
ids=$(compose ps -a --format '{{.ID}}')
for id in $previous; do
    case "$id" in *[!a-f0-9]*) exit 1 ;; esac
    forget "$id"
done
for id in $ids; do
    case "$id" in *[!a-f0-9]*) exit 1 ;; esac
    remember "$id"
done
printf '%s\n' "$file" >"$store/projects/$project.new"
mv "$store/projects/$project.new" "$store/projects/$project"
"#
        } else {
            r#"ids=$(compose ps -a --format '{{.ID}}')
compose down -t 10
for id in $ids; do
    case "$id" in *[!a-f0-9]*) exit 1 ;; esac
    forget "$id"
done
rm -f "$store/projects/$project"
"#
        };
        let script = format!("{LEDGER}{OPEN}mkdir -p \"$store/projects\"\n{change}");
        self.run(vm, &script, &[&p.file, &p.name])?;
        Ok(())
    }
}
