//! One connection to a sandbox for its containers and Linux apps.

pub mod access;
pub(crate) mod account;
pub mod apps;
pub mod podbag;
pub mod shell;

use std::process::Command;
use std::sync::Arc;

use crate::host::{Vm, VmState};
use access::Access;
use shell::{End, Limit, Line, Output, Shell, Stop};
pub use shell::{Lack, Place, Step};

fn lock_file(path: &std::path::Path) -> std::io::Result<std::fs::File> {
    let lock = std::fs::File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)?;
    lock.lock()?;
    Ok(lock)
}

impl From<&Vm> for Place {
    fn from(vm: &Vm) -> Self {
        Self {
            id: vm.id.clone(),
            name: vm.name.clone(),
            address: vm.ipv4.clone().unwrap_or_default(),
            image: vm.template.clone(),
            on: vm.state == VmState::Running,
        }
    }
}

impl Shell for Arc<Access> {
    fn run(&self, vm: &Place, script: &str, args: &[&str], limit: Limit) -> Result<Output, Lack> {
        self.as_ref().run(vm, script, args, limit)
    }

    fn follow(
        &self,
        vm: &Place,
        script: &str,
        args: &[&str],
        stop: &Stop,
        line: &mut dyn FnMut(Line),
    ) -> End {
        self.as_ref().follow(vm, script, args, stop, line)
    }

    fn command(&self, vm: &Place, args: &[&str], terminal: bool) -> Result<Command, Lack> {
        self.as_ref().command(vm, args, terminal)
    }
}
