# SSH keys

Open **Manage → SSH keys**, or search for **SSH**. Choose the connection you need.

| Section | What you can do | Where the private key stays |
| --- | --- | --- |
| Sandbox access | Sign in from this computer with `ssh dev.firecrab` | On this computer or a hardware token |
| GitHub connection | Pull from and push to private repositories inside the sandbox | In the sandbox, for your Linux account and root |

Use separate keys for these connections. Give each key only the access it needs.
The page uses local sandboxes even when you select another host.

## Use a key you have

Install OpenSSH with `ssh` and `ssh-keygen` on this computer.
Firecrab lists public keys in `~/.ssh/*.pub` automatically.
A new key stays off until you turn it on.
Importing an already listed key selects its row and leaves its name, access and sandbox choices unchanged.

1. If your key is missing, choose **Add → Import key file…**.
   Select the private file or its matching `.pub` file.
   In the browser or terminal, enter the file path on the computer running Firecrab.
2. Check the suggested name and save. Firecrab uses the key comment unless it contains an email address. To change a name later, open **… → Rename**.
   Use a unique name of 1 to 60 characters on one line.
   Renaming a key leaves the file name unchanged.
3. Choose the sandboxes this key can open. The initial choice includes all sandboxes.
4. Turn on the key. Start the sandbox and copy its SSH command.
   Paste it into a terminal on this computer.

```sh
ssh dev.firecrab
```

Firecrab uses the adjacent `.pub` file when it exists.
Without one, it asks `ssh-keygen` for the public key without prompting for a passphrase.
If that fails, supply the matching `.pub` file.
Keep the private file readable only by your account.
On macOS and Linux, check its permissions with `ls -l`.
On Windows, Firecrab asks OpenSSH to check the file permissions.
Convert PuTTY files to OpenSSH format before importing.

For a key in an SSH agent or on a token, choose **Add → Paste public key…**.
Enter a name and one public key line without any options before the key type.
Make sure OpenSSH can use the matching private key.
Firecrab accepts Ed25519, ECDSA, OpenSSH security keys and RSA keys of at least 2048 bits.

```sh
firecrab ssh-key list
firecrab ssh-key add ~/.ssh/work --name Laptop
firecrab ssh-key add - --name Token < ~/.ssh/token.pub
firecrab ssh-key rename Laptop "Work laptop"
```

Use the display name, file name without `.pub`, path or key ID in commands.
If several keys match, use the ID from `firecrab ssh-key list --json`.
Add `--json` for structured output.

## Choose sandboxes

Open **… → Choose sandboxes…** on the key row.
Select **All sandboxes, including future ones** or tick individual sandboxes.
Select at least one and save. Choosing sandboxes leaves an off key off.

```sh
firecrab ssh-key on "Work laptop" --sandbox dev --sandbox web-test
firecrab ssh-key off "Work laptop" --sandbox web-test
firecrab ssh-key off "Work laptop"
firecrab ssh-key on "Work laptop"
firecrab ssh-key on "Work laptop" --all
```

Each `on` command with `--sandbox` sets the complete list.
Plain `on` keeps the previous selection. Use `--all` to include future sandboxes again.
Removing the last selected sandbox turns the key off.
Choose a new selection before turning it on again.

SSH waits for a sandbox that is starting. It leaves a stopped sandbox off.
Run `firecrab vm start dev` to start it.
The first login may take longer while Firecrab prepares the Linux account.
If the account changes, run the updated command again.
If two sandbox names differ only in case, use the sandbox ID before `.firecrab`.

In VS Code, install Remote - SSH. Choose **Remote-SSH: Connect to Host…** and enter `dev.firecrab`.
Use the same OpenSSH configuration as in your terminal.
You can also use SCP, rsync and Git over SSH if the sandbox has the required tools.

```sh
scp notes.txt dev.firecrab:notes.txt
rsync -a src/ dev.firecrab:src/
git clone dev.firecrab:src/project.git
```

## Create a key

Choose **Add → Create a new key**. Enter a name.
Choose Ed25519 or RSA 4096. Leave the passphrase empty or enter it twice.
Save the key, choose its sandboxes and turn it on.

```sh
firecrab ssh-key new "Project laptop" --passphrase
firecrab ssh-key on "Project laptop" --sandbox dev
firecrab ssh-key new Archive --type rsa
```

The default type is Ed25519. If you omit the name, Firecrab uses `firecrab`, `firecrab-2` or the next unused name.
Firecrab uses the name as the key comment.
It replaces spaces and characters that cannot be used in file names with hyphens.
It adds `-2`, `-3` and so on to skip existing files and reserved names such as `known_hosts`.
The first example creates `~/.ssh/Project-laptop` and `~/.ssh/Project-laptop.pub` if both names are free.
Keep the private file safe.

Use `--passphrase` to enter the passphrase twice without echo in a terminal.
For automation, use `--passphrase-stdin` with a pipe from a secret manager.
Never put a passphrase on the command line.

## Connect a sandbox to GitHub

Start the sandbox. It needs Git, `openssh-client` and network access to GitHub.

1. Under **GitHub connection**, choose **Connect key** beside the sandbox.
2. Create a dedicated key inside the sandbox or import a private key.
   Importing copies the private key into the sandbox after confirmation.
   Programs and agents in that sandbox can use it.
   Replacing a managed key requires a separate confirmation.
3. Select **Add to GitHub** to copy the public key and open [New SSH key](https://github.com/settings/ssh/new).
   Choose an authentication key, paste into **Key** and save it.
4. Choose **Check connection** to see the account or deploy key repository.
   For a key with a passphrase, run `ssh -T git@github.com` inside the sandbox instead.
   Enter the passphrase when SSH asks for it.
5. Use an SSH address such as `git@github.com:owner/repo.git`. HTTPS uses different credentials.

```sh
firecrab ssh-key github dev --new --name Project
firecrab ssh-key github dev
firecrab ssh-key github dev --check
firecrab ssh-key github dev --rename "Project deploy key"
```

With no action, the command shows the public key.
For an existing key, use `firecrab ssh-key github dev --import ~/.ssh/project --name Project`.
Import a regular private key file of at most 64 KiB. Ed25519, ECDSA and RSA from 2048 bits are supported.
Use OpenSSH format for encrypted keys. An encrypted legacy PEM file lacks the public header Firecrab needs.
A hardware key needs the physical token and cannot be copied.
Outside a terminal, use `--yes` only if you intend to copy the private key and replace any managed key.

Opening the page does not contact GitHub. A connection check waits up to 10 seconds.
If GitHub rejects the key, verify the public key you added.
If GitHub is unreachable, check outbound access to port 22 from the sandbox.

**Copies and images of a sandbox can contain its private GitHub key.**
Remove the key before copying, exporting or sharing the sandbox.
Revoke it on GitHub if you already shared a copy.

## What Firecrab writes

- On this computer, `~/.firecrab/ssh/keys.json` records public keys, file paths, names and sandbox choices.
  A selection uses sandbox IDs, so it follows a rename.
  Keys enabled in 0.5.3 keep access to all sandboxes.
  The first key change or SSH connection saves the list in version 2, which 0.5.3 cannot read.
  To return to 0.5.3, first restore `~/.firecrab/ssh` and `~/.ssh/config` from your backup made before the update.
- Firecrab saves a copy of each pasted or extracted public key in `~/.firecrab/ssh/keys/<id>.pub`.
  Importing a key for sandbox access leaves the original private file in place.
- When you turn on the first key, Firecrab adds `Include ~/.firecrab/ssh/config` at the top of `~/.ssh/config`.
  If the file is read-only, add that line before any `Host` or `Match` section yourself.
  The included file selects keys and accounts and runs the proxy for `*.firecrab`.
  The proxy records sandbox host keys in `~/.firecrab/ssh/known_hosts`.
  Run `firecrab ssh-key list` after moving the program to refresh the path.
- The proxy refreshes Firecrab’s lines in `/etc/firecrab/ssh/authorized_keys` in the sandbox.
  The service keeps its own access.
- For GitHub, `~/.firecrab/ssh/github.json` on your computer records the public key, label and last check.
  In the sandbox, your account and root each have `~/.ssh/firecrab_github` and its `.pub` file.
  Firecrab keeps a record and GitHub host keys under `/etc/firecrab/ssh/`.
  It writes `/etc/ssh/ssh_config.d/50-firecrab-github.conf` or a marked section of each account’s SSH config.
  Check the effective settings with `ssh -G github.com` in the sandbox.

## Undo a change

Turn off a key or narrow its selection to revoke access in running sandboxes.
Open sessions stay open. Firecrab lists pending changes for sandboxes it cannot update immediately.
A changed or missing public key appears off. To use a replacement, verify its fingerprint, remove the old entry and import the replacement.

Choose **… → Remove from list** or run `firecrab ssh-key remove "Work laptop"`.
Your files stay in place. Firecrab deletes its own copy of a pasted or extracted public key.
Import a hidden key again to bring it back.
A different key at the same path appears automatically and starts off.
Turning off the last key removes the Include line Firecrab added.
Remove a line you added yourself by hand.

For GitHub, choose **… → Delete key** and confirm, or run the following command.

```sh
firecrab ssh-key github dev --remove
```

This removes the managed files and GitHub SSH settings from the sandbox.
For an imported key, only the sandbox copy is removed. Other computers can keep using the key.
For a key created in the sandbox, remove it from [SSH and GPG keys](https://github.com/settings/keys) or the repository’s deploy keys to revoke remaining copies.
