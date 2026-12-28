# SSH keys

Open **SSH keys** under **Manage**, just below **Linux apps**.
You can also search for `SSH`.
The page shows two connections.

| Connection | Where the private key stays | Where the public key goes |
| --- | --- | --- |
| This computer to a sandbox | On this computer | To each sandbox you connect to |
| A sandbox to GitHub | In that sandbox, for your account and root | To GitHub when you add it |

Use a separate key for each direction.
Anyone who can use a private key can act with its permissions.
Share only the public key.

## Connect to a sandbox

Use OpenSSH on the computer that runs Firecrab.
Make sure `ssh` and `ssh-keygen` are on your path.
Start the sandbox before you connect.
These commands use the local Firecrab service, even if you have selected another host.

1. Under **Connect from this computer to a sandbox**, turn on a key.
   If you need a key, select **Create a new key**.
   Firecrab creates an Ed25519 key without a passphrase and turns it on.
2. Select your sandbox.
   For example, select `dev` and choose **Copy**.
3. Paste the command into a terminal on this computer.

```sh
ssh dev.firecrab
```

The first connection can take longer while Firecrab prepares your Linux account.
If the sandbox needs a different account, Firecrab records that choice.
Run the command again if asked.
SSH waits for a sandbox that is starting.
It leaves a stopped sandbox off.
To start it yourself, run `firecrab vm start dev`.

Each enabled key works with all local sandboxes, including ones you create later.
If two names differ only in case, use the sandbox ID before `.firecrab`.
For a key on a hardware token or in an agent, make sure OpenSSH can use it.

### Use VS Code and other tools

Install the Remote - SSH extension in VS Code.
Choose **Remote-SSH: Connect to Host…** and enter `dev.firecrab`.
Use the same OpenSSH configuration as in your terminal.
The sandbox also needs the tools required by the extension.

You can use the same host with SCP, rsync and Git over SSH.
Install the corresponding tools in the sandbox first.

```sh
scp notes.txt dev.firecrab:notes.txt
rsync -a src/ dev.firecrab:src/
git clone dev.firecrab:src/project.git
```

### Manage local keys from the command line

```sh
firecrab ssh-key list
firecrab ssh-key on id_ed25519
firecrab ssh-key off id_ed25519
firecrab ssh-key new
```

Give `on` and `off` the key name without `.pub` or the path to a public key file ending in `.pub`.
A public key file holds one Ed25519, ECDSA, security key or RSA key.
RSA keys must have at least 2048 bits.
Remove any options before the key type.
If the public key changes or goes missing, Firecrab treats it as off.
Verify the new fingerprint before you turn it on again.

`new` uses `~/.ssh/firecrab` and `~/.ssh/firecrab.pub`.
If a file already exists, it tries `firecrab-2`, then the next free name.
To choose a name, run `firecrab ssh-key new project`.
Keep the private file safe.
You can also use your own passphrase-protected key.

### What changes and how to undo it

- With the first key, Firecrab adds a comment and `Include ~/.firecrab/ssh/config` at the top of `~/.ssh/config`.
  If the file is read-only, add the Include line yourself before any `Host` or `Match` section and try again.
- In `~/.firecrab/ssh/`, `keys.json` stores your choices and the public keys.
  The generated `config` selects the account and runs the Firecrab proxy for `*.firecrab`.
  The proxy records the sandbox host key in `known_hosts` before SSH verifies it.
  If you move the program, open Firecrab again or run `firecrab ssh-key list` to refresh the path.
- In the sandbox, Firecrab refreshes its marked lines in `/etc/firecrab/ssh/authorized_keys` on each connection.
  The service keeps its own access.
  The sandbox SSH server does not start trusting keys in home folders.

Turn off a key to revoke access in running sandboxes.
Open connections stay open.
A stopped sandbox gets the current keys on the next connection.
Turning off the last key removes the generated SSH configuration, host entries and saved choices.
Firecrab removes only the Include lines it added.
If you added the line yourself, remove it yourself.
Your local key files stay in place.

## Connect a sandbox to GitHub

Choose a running sandbox under **Connect from a sandbox to GitHub**.
The sandbox needs `openssh-client`, Git and network access to GitHub.
Agents running as root in this sandbox can use its GitHub key too.
Give it only the access you need.

1. Select **Create key** beside the sandbox.
2. Select **Add to GitHub**.
   Firecrab copies the public key and opens [New SSH key](https://github.com/settings/ssh/new).
3. Give the key a name, choose an authentication key and paste into **Key**.
   Save the key on GitHub.
4. Return to Firecrab and select **Check connection**.
   The result shows the GitHub account or the repository for a deploy key.
5. In the sandbox, use an SSH repository address such as `git@github.com:owner/repo.git`.
   HTTPS does not use the SSH key.

The same steps are available from your computer.

```sh
firecrab ssh-key github dev --new
firecrab ssh-key github dev
firecrab ssh-key github dev --check
```

With no flag, the GitHub command prints the public key.
Add `--json` to any `ssh-key` command for structured output.
A connection check waits up to 10 seconds for GitHub.
If GitHub rejects the key, check that you added the public key for this sandbox.
If GitHub is unreachable, check the sandbox network and outbound access to port 22.

Firecrab keeps the public key and the last check with its time in `~/.firecrab/ssh/github.json` on your computer.
Opening the page does not contact GitHub.
Use **Check again** to update the result.

### Where the GitHub key lives

The sandbox stores the same private key in `~/.ssh/firecrab_github` for your Linux account and root.
Each public copy ends in `.pub`.
Firecrab keeps a public record and [GitHub host keys](https://docs.github.com/en/authentication/keeping-your-account-and-data-secure/githubs-ssh-key-fingerprints) under `/etc/firecrab/ssh/`.
It adds `/etc/ssh/ssh_config.d/50-firecrab-github.conf`.
On systems that skip this directory, it adds a marked section to each account’s SSH configuration.
Your own settings take precedence.
If Git uses another account, check `ssh -G github.com` inside the sandbox.

**Copies and images of a sandbox can contain its private GitHub key.**
Remove the key before copying, exporting or sharing the sandbox.
Create a new key in each copy.
If you already shared a copy, revoke the key on GitHub.

### Delete the GitHub key

Open the sandbox row menu and select **Delete key**.
Confirm the deletion, or run this command on your computer.

```sh
firecrab ssh-key github dev --remove
```

This removes the managed key files and GitHub SSH settings from the sandbox.
The key stays on GitHub until you delete it in [SSH and GPG keys](https://github.com/settings/keys) or in the repository’s deploy keys.
Revoking it on GitHub also stops existing copies from using it for new connections.
