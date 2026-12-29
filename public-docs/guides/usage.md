# Check CPU, memory and disk use

## In the app

Choose **All sandboxes** at the top of the sidebar in the window or browser.
The count shows how many sandboxes are running. The three cards show the host
that runs them. On macOS and Windows this is the management machine.
The host also runs the operating system and services, so its readings can
differ from the sum of the rows.

Choose **CPU**, **Memory** or **Disk** to put the highest values first.
The rows keep their order as readings change. Choose the heading again
to restore the sidebar order. Select a row to open **Overview**.
You can see current readings next to the configured sizes until you choose **Edit**.

Point at the CPU line to see a sample's time in UTC and its value.
You can also focus the line and use the left and right arrow keys.

## In the terminal interface

Press `A` to open **All sandboxes**. Press `1`, `2` or `3` to sort by CPU,
memory or disk. Press the same key again to restore the sidebar order.
Use the up and down arrows to select a sandbox. Press `Enter` to open it.
To inspect the CPU line, press `F9` and use the left and right arrows.
Press `F9` again to finish.

## From the command line

```sh
firecrab vm stats
firecrab vm stats app-1 db-1 --once
firecrab vm stats app-1 --json
```

Omit the names to see every sandbox. You can also give one or more names or
UUIDs. If a name matches several sandboxes, use one of the listed IDs.
The table shows CPU use as a percentage and memory and disk space in MiB.
The **HOST** row covers the whole host, even if you select one sandbox.

In a terminal the table refreshes every three seconds. Press `Ctrl+C` to stop.
The command follows each selected sandbox by ID, even if you rename it.
A deleted sandbox leaves the table. If the rows do not fit, the last line
shows how many are hidden. Enlarge the terminal to see more.

Use `--once` for one table. Redirecting or piping output also gives one table.
Use `--json` for one [object with `host` and `vms`](../reference/api.md#host).
These modes report a read error immediately. The live table does so only for
its first reading. Later it keeps the last readings and shows a note while it retries.

## Read the numbers

- **CPU** shows the percentage of all processors in use. The number after
  the slash is the processor count. The line covers up to three minutes
  on a scale from 0% to 100%.
- **Host memory** shows memory in use, including cache, and total memory.
  The bar separates **Programs** from **Cache**. The host can reclaim cache
  when programs need more memory.
- **Sandbox memory** shows what the guest uses, excluding reclaimable cache,
  and the memory assigned to the sandbox.
- **Host disk** shows used space and total size on the filesystem that
  holds the sandbox disks.
- **Sandbox disk** shows used space and total size on the guest's root
  filesystem (`/`). For a stopped sandbox or an older guest, it shows the
  space the disk file occupies on the host and the configured disk size.

**High** appears at 90% or more. Disk use and size come from the used and
total columns of `df`. The filesystem can reserve space, so you can run out
of writable space before the bar reaches 100%.

## Missing readings

The app checks every three seconds while the page is visible. A blank value
in the app or a dash in the command means the reading is unavailable.
Zero is a measured value. The first CPU reading needs two samples.
Gaps in the line mark missing samples. A stopped sandbox shows only disk use.

The app keeps the last readings through two failed checks. It clears them
after three failures in a row or as soon as you switch hosts.
