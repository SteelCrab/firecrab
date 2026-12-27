//! Questions to the person at the terminal. They go to stderr: stdout belongs
//! to the command in the sandbox.

use std::io::{self, BufRead, Write};

use firecrab_api_types::ShellAccessVm;

use super::Failure;
use crate::vm::state_name;

/// Asks a yes-or-no question at the terminal.
#[cfg(target_os = "macos")]
pub(super) fn yes_or_no(question: &str, default: bool) -> Result<bool, Failure> {
    if !on_terminal() {
        return Err(unanswered(question));
    }
    confirm(
        &mut io::stdin().lock(),
        &mut io::stderr(),
        question,
        default,
    )
    .map_err(broken)
}

/// Lets the person pick one of `vms` at the terminal. Returns its index.
#[cfg(target_os = "macos")]
pub(super) fn which(vms: &[ShellAccessVm]) -> Result<usize, Failure> {
    if !on_terminal() {
        return Err(unpicked(vms));
    }
    select(&mut io::stdin().lock(), &mut io::stderr(), vms)
        .map_err(broken)?
        .ok_or_else(|| Failure("No sandbox was picked. Nothing was changed.".to_owned()))
}

#[cfg(target_os = "macos")]
fn on_terminal() -> bool {
    use std::io::IsTerminal;
    io::stdin().is_terminal() && io::stderr().is_terminal()
}

#[cfg(target_os = "macos")]
fn broken(error: io::Error) -> Failure {
    Failure(format!(
        "Could not ask at this terminal: {error}. Try again."
    ))
}

/// The failure when `question` needs an answer and nobody can give it.
pub(super) fn unanswered(question: &str) -> Failure {
    Failure(format!(
        "There is no terminal to ask: {question}\nAdd `--yes` to answer yes in advance."
    ))
}

/// The failure when one of `vms` must be picked and nobody can do it.
pub(super) fn unpicked(vms: &[ShellAccessVm]) -> Failure {
    let list: String = vms.iter().map(|vm| format!("\n  {}", row(vm))).collect();
    Failure(format!(
        "Several sandboxes have this name. Run `firecrab shell ID` with the id of one:{list}"
    ))
}

fn row(vm: &ShellAccessVm) -> String {
    format!("{}  {}  {}", vm.name, vm.id, state_name(vm.state))
}

/// Asks until the answer is clear. An empty line is the default and the end of
/// the input is a no.
fn confirm(
    input: &mut impl BufRead,
    output: &mut impl Write,
    question: &str,
    default: bool,
) -> io::Result<bool> {
    let choices = if default { "[Y/n]" } else { "[y/N]" };
    loop {
        let Some(line) = prompt(input, output, &format!("{question} {choices} "))? else {
            return Ok(false);
        };
        match line.to_ascii_lowercase().as_str() {
            "" => return Ok(default),
            "y" | "yes" => return Ok(true),
            "n" | "no" => return Ok(false),
            _ => {}
        }
    }
}

/// Asks for a number of the list until it is one. `None` at the end of the input.
fn select(
    input: &mut impl BufRead,
    output: &mut impl Write,
    vms: &[ShellAccessVm],
) -> io::Result<Option<usize>> {
    writeln!(output, "Several sandboxes have this name:")?;
    for (index, vm) in vms.iter().enumerate() {
        writeln!(output, "  {}) {}", index + 1, row(vm))?;
    }
    loop {
        let Some(line) = prompt(input, output, &format!("Number [1-{}]: ", vms.len()))? else {
            return Ok(None);
        };
        if let Ok(number) = line.parse::<usize>()
            && (1..=vms.len()).contains(&number)
        {
            return Ok(Some(number - 1));
        }
    }
}

/// One trimmed line of `input`, or `None` at its end.
fn prompt(
    input: &mut impl BufRead,
    output: &mut impl Write,
    text: &str,
) -> io::Result<Option<String>> {
    write!(output, "{text}")?;
    output.flush()?;
    // Bytes, because a line that is not UTF-8 is a wrong answer and no error.
    let mut line = Vec::new();
    if input.read_until(b'\n', &mut line)? == 0 {
        writeln!(output)?;
        return Ok(None);
    }
    Ok(Some(String::from_utf8_lossy(&line).trim().to_owned()))
}

#[cfg(test)]
mod tests {
    use firecrab_api_types::VmState;
    use uuid::Uuid;

    use super::*;

    fn answer(mut input: &[u8], default: bool) -> (bool, String) {
        let mut output = Vec::new();
        let yes = confirm(&mut input, &mut output, "Go on?", default).unwrap();
        (yes, String::from_utf8(output).unwrap())
    }

    #[test]
    fn an_empty_line_is_the_default_and_the_end_of_input_is_a_no() {
        assert_eq!(answer(b"\n", true), (true, "Go on? [Y/n] ".to_owned()));
        assert_eq!(answer(b"\n", false), (false, "Go on? [y/N] ".to_owned()));
        for default in [true, false] {
            assert!(!answer(b"", default).0);
        }
    }

    #[test]
    fn yes_and_no_are_read_in_any_case_and_anything_else_asks_again() {
        for default in [true, false] {
            for line in ["y\n", "YES\r\n", " Yes \n", "y"] {
                assert!(answer(line.as_bytes(), default).0, "{line:?}");
            }
            for line in ["n\n", "NO\n", "No"] {
                assert!(!answer(line.as_bytes(), default).0, "{line:?}");
            }
        }
        let (yes, output) = answer(b"what\n\xff\xfe\nyep\ny\nn\n", false);
        assert!(yes);
        assert_eq!(output.matches("Go on? [y/N] ").count(), 4);
    }

    #[test]
    fn a_sandbox_is_picked_by_its_number() {
        let vms = [VmState::Running, VmState::Stopped].map(|state| ShellAccessVm {
            id: Uuid::new_v4(),
            name: "dev".to_owned(),
            state,
            owner: None,
        });
        let pick = |mut input: &[u8]| {
            let mut output = Vec::new();
            let index = select(&mut input, &mut output, &vms).unwrap();
            (index, String::from_utf8(output).unwrap())
        };
        let (index, output) = pick(b"0\n3\nx\n\n2\n");
        assert_eq!(index, Some(1));
        assert!(
            output.contains(&format!("  1) dev  {}  running\n", vms[0].id)),
            "{output}"
        );
        assert!(
            output.contains(&format!("  2) dev  {}  stopped\n", vms[1].id)),
            "{output}"
        );
        assert_eq!(output.matches("Number [1-2]: ").count(), 5);
        assert_eq!(pick(b"").0, None);
    }
}
