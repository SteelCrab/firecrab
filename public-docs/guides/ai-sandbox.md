# AI Sandbox

Use [Pipe AI](pipe-ai.md#cli) to connect an account and verify a model.
The server keeps credentials and manages projects, environments and task records.
Open the Firecrab app for local coding sessions. For scripted work use the commands below.

## CLI and local stdio MCP

1. Give the project access to the resources it needs. See [host access](sandbox-access.md).
2. Use `PUT /api/ai-sandbox/projects/{id}` to create a project. Use an existing MicroVM or a [managed environment](sandbox-environments.md).
3. Inspect the project and choose the verified model.

```sh
firecrab sandbox project PROJECT_ID
firecrab ai set-default PROJECT_ID CONNECTION_ID MODEL_ID
```

4. Submit a task with a unique ID. Review its output and changes before applying any files.

```sh
firecrab sandbox run PROJECT_ID TASK_ID < task.json
firecrab sandbox wait TASK_ID --timeout-seconds 30
firecrab sandbox artifact TASK_ID ARTIFACT_ID ./result.bin
```

Use `POST /api/ai-sandbox/tasks/{id}/cancel` to request cancellation.
See [sandbox control](sandbox-control.md) for task review, file selection, artifact checks and the local MCP tools.

## Projects and guest access

Work in the selected VM with `firecrab vm console NAME` or [SSH](operations.md#console-and-ssh).
For a remote editor, use the sandbox SSH host described in [Guest runtime](../reference/guest-runtime.md).
Run verification inside the same guest and review the results before publishing an application.
Use [Pipe](pipe.md) to configure a tunnel only when a public endpoint is intended.
