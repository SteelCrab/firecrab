# Firecrab Desktop

A sandbox is a small Linux computer that runs on your computer.
Use Firecrab Desktop to create one and open a terminal in it.

## Download and install

Choose a file from [Firecrab releases](https://github.com/SteelCrab/firecrab/releases).
Check the file against the release's `SHA256SUMS`.

| Computer | Download | Install |
| --- | --- | --- |
| [Apple silicon Mac](macos.md) | `firecrab-desktop-aarch64-macos.dmg` | Open the image. Drag Firecrab to Applications and eject the image. |
| [Linux](installation.md#linux-host) with apt (preview) | `.deb` for amd64 or arm64 | Open the file with your software installer. |
| Linux with dnf (preview) | `.rpm` for x86_64 or aarch64 | Open the file with your software installer. |
| [Windows x64](windows.md) preview | `firecrab-desktop-x86_64-windows.msi` | Run the installer. Open Firecrab from Start. |

On Linux, `uname -m` reports the processor. Choose amd64 for x86_64 and
arm64 for aarch64. Use Debian 12, Ubuntu 24.04, Fedora 40 or later.
Other Linux systems need glibc 2.36 or later.

For a build without a verified signature, check the download before you continue.

- On macOS, try to open Firecrab. In **System Settings** > **Privacy & Security**, choose **Open Anyway**.
- On Windows, choose **More info** > **Run anyway**.

## Open your first terminal

1. Open **Firecrab**. On the **Set up Firecrab** page, choose **Start setup**.
   The app checks your computer. It downloads the `firecrab` command and
   installs the service if needed. It reuses an existing installation.
2. Follow the steps on the screen. On Linux, finish the service installation
   in the terminal that opens. If the service is installed but stopped,
   choose **Start service**.
3. Choose **+** beside **Sandboxes**. Pick a Linux distribution.
   Check the name and size. Choose **Create and start**.
4. Select your sandbox and choose **Open a terminal**. Run `uname -a` to see
   the Linux system. Type `exit` to leave the shell.

If a check fails, read the message on that row. Follow the suggested fix
and try again. Choose **Show commands** to see what setup runs.

### Control a sandbox

Use the switch next to the sandbox name to turn it on or off. While
Firecrab starts or stops the sandbox, the switch stays in the middle.
If chats or containers are running, review the list before turning it off.

Choose **…** on the sandbox row or on its **Overview** card. You can also
right-click the row, press and hold it on a touch screen, or use
`Shift+F10` with the row focused. On a narrow screen, use the sandbox tab.
In the terminal interface, press `Space` or `.` on a sidebar row. Press
`s` on the sandbox page to turn it on or off.

Choose **Rename** to edit the name in the row. Press `Enter` to save or
`Esc` to cancel. To change the sandbox size, choose **Change CPU, memory,
disk**. Review pending changes before restarting.

Choose **Chat** below **Find a command** to open the selected sandbox’s
chat. Choose it again to close the chat. You can also press `Cmd+J` on
macOS, `Ctrl+J` on other systems or `c` in the terminal interface.

### Check CPU, memory and disk use

Choose **All sandboxes** at the top of the sidebar. In the terminal interface,
press `A`. The three cards show the machine that runs the sandboxes.
On macOS and Windows this is the management machine. The memory bar
separates programs from cache. **High** means a bar is at least 90% full.

Choose a column heading to put the highest values first. Choose it again
to restore the sidebar order. The rows keep their order as values change.
In the terminal interface, use `1`, `2` and `3` for CPU, memory and disk.
Select a sandbox to open **Overview**. The sizes stay visible beside the
current readings until you choose **Edit**.

The CPU line covers the last three minutes. Point at it or focus it and use
the arrow keys for the sample time and value. In the terminal interface,
press `F9`, then use the left and right arrows. Press `F9` again to close.
The app checks every three seconds while the page is visible.
Gaps mark missing samples. A blank value means the reading is unavailable.

A running sandbox reports its root filesystem. For a stopped sandbox or
an older guest, the disk figure shows the space the disk file occupies on
the host. See [the command reference](../reference/cli.md#check-resource-use)
for a snapshot you can use in a script.

### Choose a sandbox size

**Small**, **Medium**, **Large** and **Extra large** set CPU and memory together.
They give a sandbox 1, 2, 4 or 8 CPUs and 2, 4, 8 or 16 GB of memory.
Open **Options** to enter your own values. To change an existing sandbox, choose **Edit**.
Use the + and − buttons or the up and down keys to adjust a number.
Memory rounds to the nearest 128 MiB. For example, enter 3 for 3072 MiB.
The service limits appear beside the fields. A disk can only grow.

Changes to a running sandbox apply after a restart.
A stack controls the name and disk of its sandboxes.
To change the resources available to all sandboxes on macOS or Windows,
see [service resources](../guides/micromanager-resources.md).

### Terminals in the app

The first terminal prepares a regular account in the sandbox. The prompt
shows the account and the sandbox name. Run `whoami` to check the account.
Use `sudo` without a password for commands that need root.

If Firecrab cannot prepare the account, the terminal opens as root. The
first line explains why. The tab shows `root@NAME`. Open a new terminal
after you fix the problem. If the sandbox is turning off, wait for it to
stop and start it again.

Files saved as root stay in `/root`. If that folder contains any visible
files or folders, the first terminal reminds you to run `sudo ls /root`.

The terminal opens in the **Terminal** tab of the sandbox. Choose **+** for
another one, up to eight in each sandbox. Each terminal has a chip. Choose
**×** on it to close the terminal. On macOS, `Cmd+C`, `Cmd+V`, `Cmd+T` and
`Cmd+W` copy, paste, open and close. On Windows and Linux, use `Ctrl+Shift`
with the same letters. Other keys go to the program in the sandbox.
To use a separate window, choose **Open in this computer’s terminal app**
at the right end of the tab. An older service or a sandbox on another
computer may prevent Firecrab from showing a terminal here. In that case,
the tab explains why and offers the same button.
Terminals end when the sandbox or the app stops. To move the keyboard out of
the terminal, press `Ctrl+Shift+Esc` on macOS or `Shift+F6` on Windows and
Linux. The keyboard goes to the chip of the terminal. Press `Enter` there to
go back.

To start in a connected folder, open the folder’s **…** menu and choose
**Open a terminal here**. The new chip shows the folder name. If the
sandbox cannot access the folder, the shell opens in your home folder
and tells you why.

The browser page has the same tab and the same terminals. There, `Cmd+T`,
`Cmd+W`, `Ctrl+Shift+T` and `Ctrl+Shift+W` stay with the browser. Use **+**
and **×** instead. The same keys move the keyboard out of the terminal.
If you switch sandboxes while a terminal opens, find its chip in the
original sandbox. If closing fails and the terminal is still open, its
chip comes back at once.

### Commands on this computer

On a command page, **Run in a terminal** starts the displayed command
on the computer running Firecrab Desktop. Its terminal appears below the
command. If `sudo` asks for a password, type it in that terminal.

You can leave the page and come back while the command runs. Choose **Stop**
to end it. The page keeps the final output and shows whether the command
finished or returned an error code. **Run again** is available for commands
that only read information. If the terminal cannot start, the page explains
why and offers **Open in this computer’s terminal app**.

On Linux, an update that replaces the running app opens in a separate
terminal. Initial setup on Linux and Windows can also use a separate terminal.

### Manual installation

To install the downloaded Linux package from a terminal, run
`sudo apt install ./filename.deb` or `sudo dnf install ./filename.rpm`.
Use the name of the file you downloaded.

To set up the command and service yourself, follow the
[Linux host instructions](installation.md#linux-host). On macOS or Windows,
install the [command](installation.md#cli-only-installation) first.
Run `firecrab service doctor`. When the checks pass, run
`firecrab service install` and `firecrab service status`.
See the [macOS](macos.md) or [Windows](windows.md) guide for details.

## Linux apps

Each Linux app opens in its own window on the computer running Firecrab
Desktop. Firecrab includes the window software for macOS, Windows and Linux.
On Linux, sign in to a graphical desktop. Both X11 and Wayland desktops work
as hosts. If you use the terminal or browser interface, keep
`firecrab-desktop` next to `firecrab-ui`.

Select **Linux apps** in a running sandbox. Choose an installed app to open
its window. A terminal app opens the sandbox’s last terminal in Firecrab.
If none is open, Firecrab starts one. To use the Linux program itself,
go to **Manage** > **Linux apps**, open the app’s **…** menu, and choose
**Open in a Linux window**. A launcher on your computer still opens the
Linux window.

To add an app, open **Linux apps** under **Manage**, choose one
and review the download and changes. Programs that need X11 cannot open yet.

Linux apps use the same account as the sandbox terminal and
[`firecrab shell`](../guides/shell.md). If you open an app first, Firecrab
shows when it is creating the account. If that fails, the app opens as
root and a notice explains why. Firecrab tries again the next time you
open an app or a terminal. Apps that require root still open as root.

## Containers

Open **Containers** in a sandbox or under **Manage**. Choose **What is
Podbag?** for a four-step guide. It is available before and after you
install Podbag. In the terminal interface, press `F6` to show or hide it.
The Podbag panel shows the installed version.
Choose **Install** or **Update** if that button appears. The panel menu
opens storage and engine settings. In the terminal interface, select the
Podbag row in the sandbox, then press `.` or `Space`. Choose **Storage** to
manage images or **Settings** to check the engine, review an update or
change whether Podbag starts with the sandbox.

Select **+** beside **Containers**. Enter an image name and review the
name, ports and storage. Choose **Change** to edit the settings.

- Leave **Memory (MiB)** empty for no limit. To set a limit, enter a whole
  number from 1 to 4294967295.
- Use port numbers from 1 to 65535. Choose an available port on the sandbox.
- For **Data path**, use an absolute path inside the container, such as
  `/data`. Leave it empty if you do not need a data volume.

Select **Add and start**. Select the new row to see its log. Choose
**Processes** to read the current list. If the request fails, choose
**Processes** again to retry. The browser also offers **Try again**.
Point to the row for the full address, running time and health.
Use **Open** for a web service or **Copy** to copy its local address.
Other people who are signed in to this computer can open these addresses too.

## Change an icon

Select the large icon on a sandbox card or the icon beside a container or
network. A sandbox or container menu also offers **Change icon**.
Select a picture to apply it. The first tile restores the default.
Use the arrow keys and Enter to choose. Press Esc to cancel.

The **+** tile accepts a PNG file up to 2 MB and 2048 pixels on each side.
Firecrab keeps a 256-pixel copy in its local data folder. The choice follows
a sandbox when you rename it and a container when you recreate it with the
same name in that sandbox. It changes only how Firecrab displays the item.
The Linux name on the sandbox card still identifies the installed system.

In the terminal interface, press **i** on the overview or a container row.
Choose a name and press Enter. To add a PNG file, use the window or browser.

## Images

A sandbox's **Images** tab lists container images. Download an image by
name or use one to create a container. Images in use cannot be deleted.
Open **Manage** → **Sandbox images** to see the systems you can use for a new
sandbox. Select **Add**, then choose a Linux version. You can also enter an
image address such as `fedora:44` and press Enter. Closing the app leaves
the download running. Open the page again to follow it or retry a failed download.

Open **…** on an image to create a sandbox with it or delete it. A sandbox
that uses an image keeps it in the list. **Clean up unused images** shows
what you can remove and how much space you can free. Review the list before
you choose **Delete**.

## AI in a sandbox

An agent runs as root in the sandbox. It can read everything there,
including saved sign-ins. Use a test account.
Keep secrets out of this sandbox.

Open **AI accounts**. Choose a running sandbox and an agent. Installation
needs 1.5 GB of free disk space and 700 MB of available memory.
Review the installation and sign in. Check **Permissions** before you
start a **New chat**. Codex runs read-only commands without asking.
With **Allow all**, commands and file changes need no approval.
The app still asks before turning off the sandbox.
MCP tools in the sandbox run without asking. ChatGPT connectors need
your approval each time because they can use an account outside the sandbox.

Up to six chats can run at once. Signing out stops that account's chats.
Quitting Firecrab Desktop stops all running chats.

## Terminal and browser

Choose **Menu** > **Open in a terminal** or **Menu** > **Open in a browser**.
You can also run the commands below. Use the first command for the terminal
or the second for the browser.

On macOS, run these commands in Terminal.

```sh
/Applications/Firecrab.app/Contents/MacOS/firecrab-ui
/Applications/Firecrab.app/Contents/MacOS/firecrab-ui --web
```

On Windows, run these commands in PowerShell.

```powershell
& "$env:ProgramFiles\Firecrab Desktop\firecrab-ui.exe"
& "$env:ProgramFiles\Firecrab Desktop\firecrab-ui.exe" --web
```

On Linux, run `firecrab-ui` or `firecrab-ui --web`.

In the terminal, press `Tab` to move between the sidebar and the page.
Use the arrow keys and `Enter` to choose an item. For the browser, keep the
terminal open. Use `--web --no-open` to print the address without opening it.
Press `Ctrl+C` in the terminal to stop the browser service.

## Languages

Choose **Menu** and **Language** to change the interface language.
For a single launch, use a language tag such as `firecrab-ui --lang en`.

## Updates

Choose **Update** in the sidebar or the tray menu. In the terminal interface,
press `u` when the new version appears at the bottom. The window and browser
show a card. **Later** hides the card for three days or until a newer release
arrives. The dot beside **Update** stays visible.

Firecrab checks for a stable release 20 seconds after startup and every six
hours. The window, browser and terminal share a result for an hour. Turn off
**Check for new versions automatically** to check only when you choose
**Check again**. A check never installs anything.

The page shows the oldest installed version and the download size for this
computer. Choose **Update now** to update the service, command and desktop
app. Running sandboxes stay on. Closing the app ends its open terminals,
commands and AI tasks. Choose **Update when done** to wait. You can cancel
while waiting, downloading or checking files. You can leave the page at any
time. If an update fails, **Try again** reuses files that passed the checks.

The app reopens after installation. On a Mac, if the new app does not report
a successful start within 30 seconds, Firecrab restores the previous app.
Windows may ask for permission. On Linux, confirm the request or use the
terminal that opens. If you see **Open the download**, install the desktop
package by hand. A command installed in a custom location needs a separate
update. See [CLI updates](../reference/cli.md#updates).

Use the version row to read changes since 0.5.0. Dots mark newer versions.
Select an animation to pause or resume it. With reduced motion, the final
picture stays on screen. **Go there** opens the feature without starting
work. After a manual installation, choose **Look** on the one-time card
to see the changes.

## Close or remove the app

If the tray or menu bar icon is visible, closing the window leaves Firecrab
there. Choose **Quit** to exit. Without a tray, closing the window exits
the app. It asks first if work is unfinished. The window has all tray actions.

Remove Linux app launchers first. Open **Linux apps** and choose
**Remove launcher** for each app that has one. On macOS, launchers appear
in Launchpad and your home folder's `Applications` folder. On Windows,
look under **Firecrab** in the Start menu. On Linux, look in the
Applications menu.

Quit the app before removing it. On macOS move Firecrab from Applications
to the Trash. On Windows use **Installed apps**. On Linux use your software
manager to remove `firecrab-desktop`. This leaves your settings, the Firecrab
command, the service and your sandboxes in place.

## Known limits

- The Mac package requires Apple silicon, macOS 15 or later and nested
  virtualization support. The Linux host needs access to `/dev/kvm`.
- The Windows preview requires WSL2 and hardware virtualization.
  The Windows desktop app and the Linux window have not been tested on
  physical computers in this release cycle.
- The Linux preview packages include tray support. Some desktops need an extension
  to show a tray. Use the same actions in the window when no icon appears.
