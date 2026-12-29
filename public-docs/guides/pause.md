# Pause and resume a MicroVM

Run these commands on a standalone VM.

```sh
firecrab vm pause VM_ID --json
firecrab vm resume VM_ID --json
```

Pause keeps the VMM alive. Its guest RAM, CPU/device state, disk lock, IP/MAC,
and network allocation remain owned by the same VM. The guest cannot handle
requests or console input while paused. Console history remains readable;
keystrokes during pause are discarded. Resume the VM before using SSH.
Memory is still allocated; pause does not reclaim RAM.

The initial feature supports standalone VM instances. MicroService-owned replicas
and internal image builders reject pause/resume so their controllers do not
replace a deliberately paused workload.

Pause/resume requires the Firecracker native execution-state API. Validate the
installed Firecracker version on each supported architecture; the managed runtime
uses v1.17.0. Include fresh SSH/HTTP and any configured vsock connection in QA.
Older versions may have [vsock resume defects](https://github.com/firecracker-microvm/firecracker/pull/6100).
External connections, application deadlines, leases, and timers can expire during
a pause. Guest clocks/timers may catch up after resume. In-flight host disk I/O
can finish after pause; this is not a consistent disk checkpoint.

After an API restart, Firecrab queries a surviving VMM and restores its actual
Running or Paused state. It does not resume a paused VM automatically.
If verification fails, the VM stays in an active intermediate state with diagnostics.
Retry Pause/Resume or use **Stop**. Never run a second VMM against its disk.
Paused VMs prevent Sleepy from shutting down their management VM.

**Stop** ends the VMM and loses its in-memory workload. A paused guest cannot
write its files first, so resume the VM before you stop it. A later **Start** boots
the guest again. Host reboot or VMM failure also loses memory. Disk-backed
suspend, snapshot restore, RAM reclamation, and migration are separate features.
