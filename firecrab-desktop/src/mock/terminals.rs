//! Terminals that run one program on this computer instead of in a sandbox.
use std::process::Command;
use std::sync::Arc;

use crate::guest::shell::{End, Lack, Limit, Line, Output, Place, Shell, Stop};
use crate::terminals::Terminals;

struct Here {
    program: String,
    /// What the sandbox answers to every question, if not the program.
    lack: Option<Lack>,
}

impl Shell for Here {
    fn run(&self, _: &Place, script: &str, _: &[&str], _: Limit) -> Result<Output, Lack> {
        if let Some(lack) = &self.lack {
            return Err(lack.clone());
        }
        // The account check hears that there is none: the program runs as it is.
        let out = if script.contains("setpriv") {
            b"no-setpriv\n".to_vec()
        } else {
            Vec::new()
        };
        Ok(Output {
            code: 0,
            out,
            err: Vec::new(),
        })
    }

    fn follow(&self, _: &Place, _: &str, _: &[&str], _: &Stop, _: &mut dyn FnMut(Line)) -> End {
        End::Code(0)
    }

    fn command(&self, vm: &Place, _: &[&str], _: bool) -> Result<Command, Lack> {
        if !vm.on {
            return Err(Lack::Off);
        }
        let mut command = Command::new("/bin/sh");
        command
            .arg("-c")
            .arg(&self.program)
            .env("LC_ALL", "C.UTF-8");
        Ok(command)
    }
}

/// Every terminal runs `program` with `sh -c`.
pub fn terminals(program: &str) -> Terminals {
    with(Here {
        program: program.into(),
        lack: None,
    })
}

/// Every question to the sandbox gets `lack`: a terminal never starts.
pub fn terminals_lacking(lack: Lack) -> Terminals {
    with(Here {
        program: String::new(),
        lack: Some(lack),
    })
}

fn with(here: Here) -> Terminals {
    let shell: Arc<dyn Shell> = Arc::new(here);
    Terminals::new(Arc::new(move || Ok(shell.clone())), Arc::new(|| {}))
}
