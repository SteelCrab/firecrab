# Sandbox control from Dashboard, CLI and MCP

All three entry points use the same `/api/ai-sandbox` REST lifecycle. Provider
tokens stay in Pipe's private server storage. Source paths refer to the API
host. Register an account in Pipe before choosing a model or project.

## Projects and task results

Project settings retain a Git ref, source-relative selected `SKILL.md` paths,
source-relative reference files, instructions and a verified model default.
Choose a borrowed MicroVM or a managed Environment. Environment tasks select
an explicit role. Task options retain dependencies, assigned agent and a bounded
retry policy. Retrying creates another task/attempt; reconnect never reruns work.

A VM reboot changes its runtime generation. The original task/attempt remains
immutable. Start a new authorized task on the current runtime.

Conversation and task board use the same task records. Review shows real tool
output, tests, file changes and retained artifacts. Apply only
selected reviewed files. Downloaded CLI/MCP artifacts are checked against their
attempt owner, byte size and SHA-256. CLI downloads create a new file rather
than replacing an existing file. MCP artifact reads are limited to 64 KiB.

```sh
firecrab sandbox project PROJECT_ID
firecrab sandbox run PROJECT_ID TASK_ID < task.json
firecrab sandbox wait TASK_ID --timeout-seconds 30
firecrab sandbox artifact TASK_ID ARTIFACT_ID ./exported-result.bin
firecrab sandbox guest PROJECT_ID TASK_ID health
firecrab sandbox guest PROJECT_ID TASK_ID processes
```

Waits accept 1–60 seconds, include their HTTP polling time and return the last
authoritative state. `reached: false` or `interrupted` does not confirm termination.
Signals return `sent: true, terminationConfirmed: false`. Inspect processes or
use task cancellation/reconciliation to confirm termination.

## Environments

The Dashboard environment form selects discovered immutable image pins and
declares roles, CPU/memory/disk limits, services, readiness dependencies,
execution modes, allowed TCP connections and retention. Agent, network and
application readiness are separate. Undeclared connections and Internet egress
stay blocked. Export required results before temporary cleanup. Retained
Workspace disks require explicit final-deletion authorization.

```sh
firecrab sandbox environment images PROJECT_ID
firecrab sandbox environment create PROJECT_ID ENVIRONMENT_ID < environment.json
firecrab sandbox environment inspect PROJECT_ID ENVIRONMENT_ID
firecrab sandbox environment reconcile PROJECT_ID ENVIRONMENT_ID
firecrab sandbox environment export PROJECT_ID ENVIRONMENT_ID
firecrab sandbox environment stop PROJECT_ID ENVIRONMENT_ID
firecrab sandbox environment resume PROJECT_ID ENVIRONMENT_ID
```

Creation identities reserve resources before side effects. After an uncertain
response, inspect/reconcile the same ID. Do not create a replacement resource
with another ID. Deletion uses the Environment's saved resource ledger and
preserves borrowed VMs, shared images and unrelated Pipe connections.

## Local stdio MCP

Run `firecrab --api http://127.0.0.1:PORT mcp` from an official MCP client.
Use `tools/list` for typed input/result schemas. Image/network discovery precedes
VM creation. `vm_create` requires an explicit `microNetworkId`. `vm_wait` proves
only lifecycle state; inspect agent/network readiness and record an actual guest
egress probe separately.

MCP `network_create.internetEnabled` defaults to `false` and
`vm_create.egressPolicy` defaults to `isolated`. Set either explicitly for each
recipe. Internet-capable networks do not override an isolated VM policy. These
MCP defaults are narrower than the existing general REST VM defaults. The VM
response reports the effective `egressPolicy`; inspect it before start.

`network_create` and `vm_create` retain a session-local `operationId`. Reuse it
with identical input after uncertainty. A name-matched candidate does not prove
ownership and cannot be deleted by session cleanup. `owned_resources` retains
creation identities. Delete receipts remove ownership only after REST GET 404.
Pending deletion keeps `deleted: null` and `owned: true`. EOF and disconnect do
not delete resources. Existing-VM network reassignment remains unsupported until
its REST capability exists.

`scripts/sandbox-mcp-session.mjs` is an interactive official SDK client for QA.
Supply the binary, installed `@modelcontextprotocol/sdk` directory, approved
loopback API and a new private trace file. It starts read-only by default. Send
one `{name, arguments}` JSON line at a time, inspect its actual result, then
choose the next call. It does not provision resources automatically. The full
SDK tool list and I/O are retained in the 0600 trace. Use
`mutations-authorized` only after the operator approves the exact QA runtime.

Fixture tests and SDK/fixture compatibility do not complete real provider or
MicroVM acceptance. Canvas/PTY integration remains governed by the separate
foundation handoff and #496.
