# Update Firecrab from the app

Choose **Update** in the sidebar or the tray menu. In the terminal interface,
press `u` when the new version appears at the bottom. The window and browser
show a card. **Later** hides the card for three days or until a newer release
arrives. The dot beside **Update** stays visible.

Firecrab checks for a stable release 20 seconds after startup and every six
hours. The window, browser and terminal share a result for an hour. Turn off
**Check automatically** to check only when you choose **Check again**. A
check never installs anything.

The page shows the oldest installed version and the download size for this
computer. Choose **Update now** to update the service, command and desktop
app. Running sandboxes stay on. Closing the app ends its open terminals,
commands and AI tasks. Choose **When they are done** to wait. You can cancel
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

## Server updates

After the first update from 0.5.3 on a Linux server, `firecrab status` may report a missing `firecrab-ui`.
Run the install command shown in the status, including any `PREFIX` setting. See [On a server without a screen](../getting-started/installation.md#on-a-server-without-a-screen).
