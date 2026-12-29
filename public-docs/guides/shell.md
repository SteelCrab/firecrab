# Linux shell on macOS

`firecrab shell` opens a Linux shell in a sandbox of your Mac.
A sandbox is a Firecrab MicroVM, a small virtual machine.
It is similar to the way WSL gives Windows a Linux shell.
The command works on macOS only for now.

## Before you start

`firecrab shell` needs Firecrab 0.5.0 or later.

[Install microManager on macOS](../getting-started/macos.md) first.

```sh
firecrab service status
```

`firecrab shell` starts the service when it is off.
It does not restart a management VM that is already running.

## Open your first shell

```sh
firecrab shell
```

The first run asks before it creates the sandbox `ubuntu`:

```text
No sandbox named ubuntu yet. Create it? (Ubuntu, 2 CPUs, 4 GiB memory, 16 GiB disk) [Y/n]
Downloading the Ubuntu image…
Creating the sandbox…
Starting…
Adding the account `alex`…
alex@ubuntu:~$
```

The first run needs the internet.
You get:

- Ubuntu 26.04 with `bash` and `sudo`. Firecrab also tries to install `git` and `less`.
- An account with your Mac user name. It is `dev` when that name cannot be used in the sandbox.
- `sudo` without a password.
- A shell that starts in the home folder of the account.

We measured these times on a Mac with an M5 chip:
a new sandbox gives a prompt after about 90 seconds, a stopped one after about 6 seconds,
and a running one in less than a second.
The first run also depends on the network.

`exit` leaves the shell.
The sandbox keeps running.
`firecrab service stop`, `restart` and `repair`, and a restart of the Mac, stop every sandbox.
Programs in it end. Files stay.

## Run one command

Put the command after `--`:

```sh
firecrab shell -- uname -a
firecrab shell -- sh -c 'cd project && git status'
```

The command runs in a login shell, in the home folder.
Each argument arrives unchanged.
Use `sh -c` for pipes, `&&` and variables of the sandbox.

Stdin, stdout and stderr of the command pass through.
Messages and questions of `firecrab shell` go to stderr, so stdout has only the output of the command.

```sh
firecrab shell -- cat /etc/os-release > os-release.txt
```

## Ctrl-C and terminals

The command uses a terminal when stdin and stdout are both terminals.
Then Ctrl-C is a key for the program in the sandbox, as in every `ssh` session.

Without a terminal, for example in a script or a pipe:

1. The first and the second signal (Ctrl-C, `TERM`, `HUP`) both go to the program in the sandbox.
2. The third one ends the connection.
   The exit code is 128 plus the signal number.

When a signal cannot be delivered, stderr says `Could not pass the signal to the sandbox. The command may still run there.`
The next signal is tried again. The third one ends the connection.

When a delivery takes longer than 2 seconds, the next signal ends the connection.

When `firecrab shell` ends the connection, stderr says:

```text
Disconnected. The command may still run in the sandbox. Open `firecrab shell` to check.
```

## Exit codes

| Code | Meaning |
| --- | --- |
| Code of the command or shell | The command ran and ended |
| `125` | `firecrab shell` failed before the command started. You also get it when you answer no |
| `255` | The connection to the sandbox was lost, or the command itself returned `255`. stderr has a line in both cases |
| `128` + signal number | A signal ended the program or the connection. Ctrl-C gives `130` |
| `2` | The command line cannot be read, for example an unknown option |

A size outside the limits gives `125`.
A size that cannot be read, such as `--ram 4GB` or `--cpu 300`, gives `2`.
A command can return `125` or `255` itself.
For `125`, read stderr to see which side failed.
For `255`, stderr cannot always tell.

## Names and distributions

```sh
firecrab shell                      # the sandbox "ubuntu"
firecrab shell dev                  # the existing sandbox "dev"
firecrab shell dev --distro ubuntu  # "dev"; create it when it does not exist
```

The name can also be the ID of the VM.
`ubuntu` is the only distribution that `firecrab shell` can create for now.

A new name without `--distro` is an error, except for the name `ubuntu`.
The error lists your sandboxes.
A new name has up to 64 ASCII letters, numbers, `.`, `_` or `-`, and starts with a letter or number.

When several sandboxes have the same name, a terminal asks you to pick one.
In a script, use the ID.

`firecrab shell` does not open a VM that another Firecrab feature runs.
Examples are MicroService replicas and AI environments.

## Open a VM that you already have

You can open an existing sandbox that runs Ubuntu, Debian, Kali Linux, Alpine Linux,
Fedora, Rocky Linux, AlmaLinux, Oracle Linux, Amazon Linux, openSUSE or Arch Linux.
If you saved a current host, read [the note about it](#stop) before you run `firecrab vm`.

```sh
firecrab vm list
firecrab shell VM_NAME
```

Firecrab starts a stopped VM and resumes a paused VM.
The first time, it asks before it changes the VM:

```text
Add the account alex with password-free sudo to VM_NAME? [Y/n]
```

The shell uses the same account as the terminals and Linux apps in Firecrab Desktop.
If the sandbox needs packages, connect it to the internet.
Firecrab installs the missing account tools. The shell can open without `git` or `less`.
If Firecrab cannot prepare the account, the command reports the reason and exits with code `125`.
It does not fall back to a root shell.

Files from an earlier root session stay in `/root`.
The first interactive shell or Desktop terminal reminds you to run `sudo ls /root`
if it finds files or folders there whose names do not start with a dot.
Commands after `--` leave the reminder for your next interactive session.

A VM that an older Firecrab started must be restarted once.
The command asks first, because programs in the VM stop:

```text
VM_NAME was started by an older Firecrab. Restart it now? Programs running in it will stop. [y/N]
```

## Size of a new sandbox

| Option | Default | Allowed values |
| --- | --- | --- |
| `--cpu N` | 2 | 1–32 |
| `--ram MIB` | 4096, or less on a small management VM | 1024, 2048, 4096, 8192, 16384 or 32768 |
| `--disk-gb GIB` | 16 | 8–500 |

```sh
firecrab shell build --distro ubuntu --cpu 4 --ram 8192 --disk-gb 32
```

The default memory is the largest power of two within half of the management VM memory.
It is at most 4096 MiB and at least 1024 MiB.
The options apply only to a new sandbox.
To give the management VM more, see [resources](micromanager-resources.md).

## Scripts and questions

The command asks only when stdin and stderr are terminals.
Without a terminal, a run that needs an answer ends with `125`.
`--yes` (`-y`) answers yes to every yes-or-no question:

```sh
firecrab shell ci --distro ubuntu --yes -- git --version
```

It does not pick one of several sandboxes with the same name. Use the ID for that.
`--yes` also allows the restart of a VM from an older Firecrab. Programs in the VM stop.

## Stop

`firecrab shell` always uses the service of this Mac.
It refuses `--host`, and an `--api` or `FIRECRAB_API` that points somewhere else.
It ignores a saved current host.

`firecrab vm` commands do use a saved current host.
They can then reach a VM with the same name on another computer.
When you saved one, add `--api http://127.0.0.1:5523` to each `firecrab vm` command.

```sh
firecrab vm stop ubuntu
```

A stopped sandbox keeps its files.

## Delete

This removes the sandbox and its disk.
It asks nothing, and there is no undo.
Stop the sandbox first.
When you saved a current host, add `--api http://127.0.0.1:5523` here too.

```sh
firecrab vm delete ubuntu
```

## Who can reach a sandbox

Every local user of this Mac can get the key of a sandbox from the local API.
The key opens every account of the sandbox, also `root`.
This is how Firecrab already works for all VMs.
See [API](../reference/api.md) and [guest SSH](../reference/guest-runtime.md#ssh).

## Other shells in Firecrab

| Command | What you get |
| --- | --- |
| `firecrab shell` | Your account in a sandbox, a MicroVM for your own work |
| `firecrab vm console VM` | The serial console of a VM, as root |
| `firecrab service shell` | A root shell in the management VM that runs Firecrab itself |
| `firecrab sandbox` | [AI Sandbox](ai-sandbox.md): tasks for coding agents. It does not open your shell |

## Known limits

- systemd does not run in a sandbox that `firecrab shell` creates, so `systemctl` does not work.
  Start a server program directly.
- A program that you start with `&` in `sh -c` behaves in two ways:
  - From a terminal, `firecrab shell -- sh -c './server &'` ends at once, and the program stops with it.
    `nohup` does not help.
  - Without a terminal, the program stays.
    It keeps `firecrab shell` open as long as it keeps the output open.

  This works in both cases:
  `firecrab shell -- sh -c 'setsid -f ./server > server.log 2>&1'`
- `su`, `passwd` and `mount` do not work for a normal user in imported images. Use `sudo`.
  The import removes the set-user-ID bits.
- `firecrab shell` can create only Ubuntu sandboxes.
  You can [open an existing sandbox](#open-a-vm-that-you-already-have) with another Linux distribution.
- It works on macOS only.

## Problems and answers

| Message or symptom | What to do |
| --- | --- |
| `Recovery: run ...` after a service error | Run the command that the line names. `repair` stops every sandbox: programs in it end, files stay |
| `The Firecrab service is older than this command.` | Run `firecrab update --apply` |
| The service belongs to another Firecrab installation | Run `firecrab service status` and check `FIRECRAB_MICROMANAGER_HOME` |
| `NAME was started by an older Firecrab.` | Answer `y` to restart the VM. In a script, add `--yes`. Programs in the VM stop |
| `The first use of a sandbox needs the internet.` | Check the connection of the Mac, then run the command again |
| `warning: no internet` | The sandbox opened, but it cannot resolve names. See [Troubleshooting](troubleshooting.md#internet-access-fails) |
| The sandbox refuses the login | After 30 seconds the command ends with the reason. Run `firecrab vm console NAME` |
| ``Could not create `NAME`: ...`` | The image or the kernel could not be downloaded, or the VM could not be made. Check the connection of the Mac, then run the same command again |
| `` `NAME` was deleted. Run the same command again. `` | Another terminal deleted the sandbox while the command waited. Run the same command again |
| `` `NAME` was stopped again. Run the same command again. Boot messages: firecrab vm logs NAME `` | Another terminal stopped the sandbox while the command waited. Run the same command again |
| `` `NAME` was paused again. Run the same command again. `` | Another terminal paused the sandbox while the command waited. Run the same command again |
| `Still waiting for NAME.` | The command waits up to 10 minutes. Check `firecrab vm logs NAME` |
| `Not enough disk space` | Delete what you do not need, or use a smaller `--disk-gb` |
| `No supported package manager was found` | Use `firecrab vm console NAME` to install the listed tools as root. Run `firecrab shell NAME` again |
| `No account was added` | Check whether your login name and `dev` are already taken by accounts, groups or home folders |
| `Firecrab could not write its files to this disk.` | The disk of the VM may be full. Free space with `firecrab vm console NAME`, then restart the VM |
| `warning: the previous shutdown was not clean` | See [Troubleshooting](troubleshooting.md#previous-shutdown-was-not-clean) |

## Related

- [microManager on macOS](../getting-started/macos.md)
- [Guest runtime](../reference/guest-runtime.md#firecrab-shell-account)
- [CLI](../reference/cli.md)
