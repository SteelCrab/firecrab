import { test } from "node:test";
import assert from "node:assert/strict";
import { fileURLToPath } from "node:url";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { chromium } from "playwright-core";
import { expect } from "@playwright/test";
import { createFixtureServer, vm } from "./fixture-server.mjs";

const session = (id, name, state, kind = "codex") => ({
  id,
  name,
  role: name === "Builder" ? "Implementation" : "Review",
  kind,
  cwd: `/workspace/project/${name.toLowerCase()}`,
  model: "",
  workspaceId: `w-${id}`,
  paneId: `p-${id}`,
  closed: state === "closed",
  launchError: null,
  state,
});
async function setup(
  t,
  {
    hash = "#/ai-sandbox",
    width = 1440,
    locale = "en",
    empty = false,
    mismatch = false,
    select = true,
    selectCli = true,
    ready = true,
    authenticated = true,
    project = true,
    github,
    view = "terminals",
  } = {},
) {
  const fixture = await createFixtureServer(
    fileURLToPath(new URL("../dist", import.meta.url)),
    1,
  );
  let browser;
  t.after(async () => {
    await browser?.close();
    await fixture.close();
  });
  fixture.handlers.set("GET /api/host", ({ send }) =>
    send(200, {
      loadAverage1m: 1,
      memoryTotalMib: 4096,
      memoryAvailableMib: 2048,
      diskTotalGib: 64,
      diskAvailableGib: 32,
      uptimeSeconds: 60,
      platform: {
        os: "macos",
        name: "macOS",
        architecture: "arm64",
        virtualization: "Virtualization.framework",
        controllerId: "native-controller",
      },
    }),
  );
  browser = await chromium.launch({ headless: true });
  const page = await browser.newPage({ viewport: { width, height: 900 } });
  await page.addInitScript(
    (value) => localStorage.setItem("firecrab.locale", value),
    locale,
  );
  await page.route(`${fixture.url}/`, async (route) => {
    const response = await route.fetch();
    await route.fulfill({
      response,
      body: (await response.text()).replace(
        "<head>",
        '<head><meta name="firecrab-resource-endpoint" content="/__firecrab_resources/api/service/resources">',
      ),
    });
  });
  const state = {
    agents: empty
      ? []
      : [
          session("builder", "Builder", "working"),
          session("reviewer", "Reviewer", "blocked", "claude"),
        ],
    calls: [],
    fail: false,
    ready,
    authenticated,
    preparing: false,
    github: github || {
      state: authenticated
        ? "connected"
        : ready
          ? "disconnected"
          : "unavailable",
    },
    project: project
      ? {
          vmId: "vm-one",
          repository: "https://github.com/example/project.git",
          branch: "main",
          path: "/workspace/firecrab/project",
          state: "ready",
        }
      : null,
  };
  state.previews = [];
  state.streams = [];
  state.keys = [];
  state.search = {
    query: "playwright",
    count: 2,
    skills: [
      {
        name: "playwright-cli",
        skill: "playwright-cli",
        source: "microsoft/playwright-cli",
        installs: 206087,
      },
      {
        name: "webapp-testing",
        skill: "webapp-testing",
        source: "anthropics/skills",
        installs: 196046,
      },
    ],
  };
  state.searchError = null;
  state.vmSkills = { node: "missing", skills: [] };
  state.driverAuth = {};
  state.driverReady = {};
  state.preparation = null;
  state.copilot = false;
  // Invented entries; null makes the VM's Codex fail to list its models.
  state.codexModels = [
    { id: "sample-pro", name: "Sample Pro" },
    { id: "sample-mini", name: "Sample Mini" },
  ];
  const rulesDoc = (text) => {
    const lines = text.replace(/\n$/, "").split("\n");
    const blocks = [];
    lines.forEach((line, i) => {
      if (line.trim()) blocks.push({ start: i, end: i + 1 });
    });
    return {
      state: "ready",
      reason: null,
      exists: true,
      text,
      digest: `d${text.length}`,
      blocks,
    };
  };
  state.rulesDoc = rulesDoc;
  state.rules = rulesDoc(
    "# Rules\n\n- Run tests.\n- Write English PR titles.\n",
  );
  state.refineError = null;
  state.applyError = null;
  state.files = {
    "": {
      entries: [
        { name: "docs", kind: "directory" },
        { name: "src", kind: "directory" },
        { name: "README.md", kind: "file" },
        { name: "shared", kind: "symlink" },
      ],
      truncated: false,
    },
    src: {
      entries: [
        { name: "components", kind: "directory" },
        { name: "main.ts", kind: "file" },
      ],
      truncated: false,
    },
    "src/components": {
      entries: [{ name: "App.tsx", kind: "file" }],
      truncated: true,
    },
    docs: { entries: [], truncated: false },
  };
  state.fileCalls = [];
  state.filesGate = null;
  await page.routeWebSocket("**/agents/microvms/*/*/terminal?*", (socket) => {
    const url = new URL(socket.url());
    const parts = url.pathname.split("/");
    const id = parts.at(-2);
    const agent = state.agents.find((a) => a.id === id);
    const text =
      agent?.role === "authentication"
        ? "Open the sign-in link and enter the code. No task has started."
        : id === "reviewer"
          ? "Reviewing src/server.ts\r\nApproval required: inspect the changes and reply."
          : "$ codex\r\nImplementing the health endpoint\r\nBuild completed";
    let seq = 0;
    const stream = {
      id,
      url,
      socket,
      frame(text, full = false) {
        socket.send(
          JSON.stringify({
            type: "terminal.frame",
            seq: ++seq,
            width: Number(url.searchParams.get("cols")),
            height: Number(url.searchParams.get("rows")),
            encoding: "ansi",
            full,
            bytes: Buffer.from(text).toString("base64"),
          }),
        );
      },
    };
    state.streams.push(stream);
    stream.frame("\x1b[2J\x1b[H" + text, true);
    socket.onMessage((message) => {
      const value = JSON.parse(String(message));
      state.keys.push({ id, ...value });
    });
  });
  await page.route(
    "**/__firecrab_resources/api/service/agents**",
    async (route) => {
      const request = route.request();
      const endpoint = new URL(request.url()).pathname;
      const scope = endpoint.split("/agents/microvms/")[1] || "";
      const vmId = scope.split("/")[0];
      const rest = scope.split("/").slice(1).join("/");
      const path = rest ? `/${rest}` : "";
      const body = request.method() === "POST" ? request.postDataJSON() : null;
      state.calls.push({
        endpoint: new URL(request.url()).pathname,
        path,
        method: request.method(),
        body,
        headers: request.headers(),
      });
      if (endpoint.endsWith("/api/service/agents/skills/search")) {
        if (state.searchError)
          return route.fulfill({
            status: 400,
            json: { error: state.searchError },
          });
        return route.fulfill({ json: state.search });
      }
      if (path === "/skills") {
        if (request.method() === "POST") {
          let result = null;
          if (body.action === "install") {
            state.vmSkills = {
              node: "ready",
              skills: [
                ...state.vmSkills.skills.filter((s) => s.name !== body.skill),
                {
                  name: body.skill,
                  source: body.source,
                  agents: ["Claude Code", "Codex"],
                  status: "tracked",
                },
              ],
            };
            result = [
              {
                name: body.skill,
                status: "installed",
                agents: ["Claude Code", "Codex"],
                security: { gen: "low", socket: "0 alerts", snyk: "low" },
              },
            ];
          }
          if (body.action === "remove")
            state.vmSkills = {
              ...state.vmSkills,
              skills: state.vmSkills.skills.filter(
                (s) => s.name !== body.skill,
              ),
            };
          return route.fulfill({ json: { result, installed: state.vmSkills } });
        }
        return route.fulfill({ json: state.vmSkills });
      }
      if (path === "/previews")
        return route.fulfill({ json: { previews: state.previews } });
      if (path === "/rules") return route.fulfill({ json: state.rules });
      if (path === "/rules/refine") {
        if (state.refineError)
          return route.fulfill({
            status: 400,
            json: { error: state.refineError },
          });
        const lines = state.rules.text.split("\n");
        const block =
          body.mode === "edit" ? state.rules.blocks[body.block] : null;
        return route.fulfill({
          json: {
            mode: body.mode,
            block: body.mode === "edit" ? body.block : null,
            before: block ? lines.slice(block.start, block.end).join("\n") : "",
            after: body.previous
              ? "- Always run every test before each commit."
              : "- Always run tests before commit.",
            cli: body.cli,
            name: body.cli === "claude" ? "Claude Code" : "Codex",
            model: "",
            digest: body.digest,
          },
        });
      }
      if (path === "/rules/apply") {
        if (state.applyError)
          return route.fulfill({
            status: 400,
            json: { error: state.applyError },
          });
        state.rules = state.rulesDoc(
          state.rules.text.replace("- Write English PR titles.", body.text),
        );
        return route.fulfill({ json: { ...state.rules, warning: null } });
      }
      if (path === "/prepare" && request.method() === "POST") {
        state.preparing = true;
        state.preparingCli = body.cli;
        return route.fulfill({
          json: { state: "installing", cli: body.cli, step: 1 },
        });
      }
      if (path === "/login" && request.method() === "POST") {
        const agent = {
          ...session(
            body.id,
            body.cli === "github" ? "GitHub sign in" : "Codex sign in",
            "blocked",
            body.cli,
          ),
          role: "authentication",
          cwd: "/root",
        };
        state.agents.push(agent);
        return route.fulfill({ json: agent });
      }
      if (path === "/github" && request.method() === "POST") {
        state.github = {
          state: "pending",
          userCode: "AB12-CD34",
          verificationUri: "https://github.com/login/device",
        };
        return route.fulfill({ json: state.github });
      }
      if (path === "/github/repositories")
        return route.fulfill({
          json: {
            repositories: state.repositories || [
              {
                name: "example/private-project",
                private: true,
                archived: false,
              },
            ],
          },
        });
      if (path === "/codex/models")
        return state.codexModels
          ? route.fulfill({ json: { models: state.codexModels } })
          : route.fulfill({
              status: 400,
              json: { error: "MicroVM: codex timed out" },
            });
      if (path === "/project/files") {
        const folder = new URL(request.url()).searchParams.get("path") ?? "";
        state.fileCalls.push(folder);
        await state.filesGate;
        const listing = state.files[folder];
        if (!listing)
          return route.fulfill({
            status: 400,
            json: { error: "This folder no longer exists." },
          });
        return route.fulfill({ json: { path: folder, ...listing } });
      }
      if (path === "/project" && request.method() === "POST") {
        state.project = {
          vmId,
          repository: body.repository
            ? `https://github.com/${body.repository}.git`
            : null,
          branch: body.branch,
          path: "/workspace/firecrab/project",
          state: "ready",
        };
        return route.fulfill({ json: state.project });
      }
      if (path === "/tasks" && request.method() === "POST") {
        const kind = body.cli || "codex";
        const agent = {
          ...session(
            body.id,
            body.input.trim().split("\n")[0].slice(0, 30),
            "idle",
            kind,
          ),
          cwd: "/workspace/firecrab/project",
          model: body.model,
          effort: body.effort,
        };
        state.agents.push(agent);
        return route.fulfill({ json: agent });
      }
      if (!path) {
        if (request.method() === "POST")
          return route.fulfill({
            status: 405,
            json: { error: "Start a task instead" },
          });
        if (state.fail)
          return route.fulfill({
            status: 503,
            json: { error: "Native runtime unavailable" },
          });
        return route.fulfill({
          json: {
            available: state.ready,
            running: !empty,
            controllerId: mismatch ? "other-controller" : "native-controller",
            vmId,
            github: state.github,
            project: state.project,
            githubConnected: state.github.state === "connected",
            githubAvailable: state.ready,
            preparation: state.preparing
              ? {
                  state: "installing",
                  cli: state.preparingCli || "codex",
                  step: 2,
                  log: "Installing Herdr",
                }
              : state.preparation,
            reason: null,
            drivers: [
              {
                id: "codex",
                name: "Codex",
                available: state.driverReady.codex ?? state.ready,
                authenticated: state.driverAuth.codex ?? state.authenticated,
              },
              {
                id: "claude",
                name: "Claude Code",
                available: state.driverReady.claude ?? state.ready,
                authenticated: state.driverAuth.claude ?? state.authenticated,
              },
              { id: "gemini", name: "Gemini CLI", available: false },
              ...(state.copilot
                ? [{ id: "copilot", name: "GitHub Copilot", available: true }]
                : []),
            ],
            agents: state.agents,
          },
        });
      }
      const [id, op] = path.slice(1).split("/"),
        agent = state.agents.find((a) => a.id === id);
      if (!agent)
        return route.fulfill({
          status: 404,
          json: { error: "Missing fixture agent" },
        });
      if (op === "automation") {
        state.automation ||= {
          vmId,
          agentId: id,
          config: {
            testCommand: "npm ci && npm test",
            buildCommand: "npm run build",
            startCommand: "npm run dev -- --host 0.0.0.0 --port 3000",
            port: 3000,
          },
          repository: "https://github.com/example/project",
          branch: "firecrab/task-test",
          head: "abcdef1",
          workflowConfigured: false,
          run: null,
        };
        if (request.method() === "POST") {
          if (body.action === "configure_ci")
            state.automation.workflowConfigured = true;
          if (body.action === "run")
            state.automation.run = {
              id: body.id,
              state: "running",
              phase: "tests",
              exitCode: null,
              appReady: false,
              config: body.config,
              log: "Running tests",
            };
          if (body.action === "start_preview")
            state.automation.preview = {
              running: true,
              publicUrl: "https://qa-preview.trycloudflare.com",
              error: null,
            };
          if (body.action === "stop_preview") state.automation.preview = null;
          if (body.action === "check_preview")
            return route.fulfill({
              json: {
                url: "https://qa-preview.trycloudflare.com",
                status: 200,
                ok: true,
                latencyMs: 42,
              },
            });
          if (body.action === "github")
            return route.fulfill({ json: { runs: [] } });
        }
        return route.fulfill({ json: state.automation });
      }
      if (op === "resume") {
        agent.hasPendingTask = false;
        return route.fulfill({ json: agent });
      }
      if (op === "close") {
        agent.closed = true;
        agent.state = "closed";
        return route.fulfill({ json: agent });
      }
      if (op === "name") {
        agent.name = body.name.trim();
        return route.fulfill({ json: agent });
      }
      return route.fulfill({
        json: {
          agent,
          text:
            agent.role === "authentication"
              ? "Open the sign-in link and enter the code. No task has started."
              : agent.name === "Reviewer"
                ? "Reviewing src/server.ts\nApproval required: inspect the changes and reply."
                : "$ codex\nImplementing the health endpoint\n✓ Build completed\nRunning focused tests…",
        },
      });
    },
  );
  await page.goto(`${fixture.url}/${hash}`);
  await expect(
    page.getByRole("heading", {
      name: "AI Sandbox",
      exact: true,
    }),
  ).toBeVisible();
  if (select) {
    await page
      .getByRole("combobox", { name: "MicroVM", exact: true })
      .selectOption(fixture.state.vms[0].id);
    // An installed CLI is already checked; otherwise choose Codex to install.
    if (selectCli && !ready)
      await page.getByRole("checkbox", { name: "Codex", exact: true }).check();
  }
  if (select && selectCli && ready && authenticated && project) {
    await page
      .locator(".am-quick-sidebar")
      .getByRole("button", {
        name: locale === "ko" ? "AI 작업" : "AI tasks",
        exact: true,
      })
      .click();
    if (view === "terminals")
      await page
        .getByRole("button", {
          name: locale === "ko" ? "터미널" : "Terminals",
          exact: true,
        })
        .click();
  }
  return { fixture, page, state };
}

for (const [width, locale] of [
  [1440, "en"],
  [390, "ko"],
  [1440, "ko"],
])
  test(`CLI agent sessions stay separate at ${width}px in ${locale}`, async (t) => {
    const { fixture, page, state } = await setup(t, { width, locale });
    const builder = page.getByRole("region", { name: "Builder", exact: true }),
      reviewer = page.getByRole("region", { name: "Reviewer", exact: true });
    await expect(builder).toBeVisible();
    await expect(reviewer).toBeVisible();
    const editor = builder.getByRole("link", {
      name: "Web VS Code",
      exact: true,
    });
    const editorUrl = new URL(await editor.getAttribute("href"));
    const editorQuery = new URLSearchParams(editorUrl.hash.split("?")[1]);
    assert.equal(editorQuery.get("vm"), fixture.state.vms[0].id);
    assert.equal(editorQuery.get("editor"), "builder");
    assert.equal(editorQuery.get("controller"), "native-controller");
    await expect(editor).toHaveAttribute("target", "_blank");
    await expect(
      builder.locator('.am-pane-heading [data-agent-kind="codex"] img'),
    ).toBeVisible();
    await expect(
      reviewer.locator('.am-pane-heading [data-agent-kind="claude"] img'),
    ).toBeVisible();
    const builderChoice = page
      .locator(".am-agent")
      .filter({ hasText: "Builder" });
    await expect(builderChoice).toHaveAttribute("aria-pressed", "true");
    await builderChoice.click();
    await expect(builderChoice).toHaveAttribute("aria-pressed", "false");
    await expect(builder).toHaveCount(0);
    await expect(reviewer.getByRole("log")).toBeVisible();
    await builderChoice.click();
    await expect(builder).toBeVisible();
    await expect(reviewer.getByRole("log")).toContainText("Approval required");
    const builderInput = builder.getByRole("textbox"),
      reviewerInput = reviewer.getByRole("textbox");
    await expect(builderInput).toBeEnabled();
    await expect(reviewerInput).toBeEnabled();
    await builderInput.pressSequentially("Implement a health endpoint");
    await reviewerInput.pressSequentially("Review authentication");
    await builderInput.press("Enter");
    const input = (id) =>
      state.keys
        .filter((k) => k.id === id && k.type === "terminal.input")
        .map((k) => Buffer.from(k.bytes, "base64").toString())
        .join("");
    await expect
      .poll(() => input("builder"))
      .toBe("Implement a health endpoint\r");
    await expect.poll(() => input("reviewer")).toBe("Review authentication");
    assert.equal(state.calls.filter((c) => c.method === "POST").length, 0);
    await expect(page.locator(".am-input")).toHaveCount(0);
    const attached = state.streams.find((v) => v.id === "builder");
    assert.equal(
      attached.url.searchParams.get("controller"),
      "native-controller",
    );
    assert.ok(
      attached.url.pathname.includes(
        `/microvms/${fixture.state.vms[0].id}/builder/terminal`,
      ),
    );
    await expect(
      reviewer.getByRole("button", { name: "Enter", exact: true }),
    ).toHaveCount(0);
    await reviewer.locator(".am-more > summary").click();
    await reviewer
      .getByRole("button", {
        name: locale === "ko" ? "작업 중단" : "Interrupt task",
        exact: true,
      })
      .click();
    assert.deepEqual(
      state.calls.filter((c) => c.method === "POST").at(-1).body,
      { key: "ctrl+c" },
    );
    const before = state.calls.filter((c) => c.method === "POST").length;
    await page.reload();
    await expect(page.getByRole("log").first()).toBeVisible();
    assert.equal(state.calls.filter((c) => c.method === "POST").length, before);
    assert.equal(
      fixture.requests.filter(
        (r) => r.path.startsWith("/api/vms") && r.method !== "GET",
      ).length,
      0,
    );
    assert(
      await page.evaluate(
        () => document.documentElement.scrollWidth <= innerWidth,
      ),
    );
    await page.screenshot({
      path: join(tmpdir(), `firecrab-agents-${locale}-${width}.png`),
      fullPage: false,
    });
  });

test("work calls an agent only when a task is submitted", async (t) => {
  const { page, state } = await setup(t, { empty: true });
  await page.setViewportSize({ width: 1280, height: 720 });
  const entryHeading = await page
    .getByRole("heading", { name: "What shall we work on?", exact: true })
    .boundingBox();
  const frameHeading = await page.locator(".screen-header").boundingBox();
  assert(
    entryHeading.y >= frameHeading.y + frameHeading.height,
    "Task heading must remain reachable in a short viewport",
  );
  await expect(
    page.getByRole("button", { name: "New agent", exact: true }),
  ).toHaveCount(0);
  assert.equal(state.calls.filter((c) => c.method === "POST").length, 0);
  await expect(
    page.getByRole("button", { name: "New task", exact: true }),
  ).toBeEnabled();
  const dialog = page.locator(".am-inline-task");
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await expect(dialog.getByLabel("Name", { exact: true })).toHaveCount(0);
  await expect(
    dialog.getByRole("button", { name: "Start task", exact: true }),
  ).toBeDisabled();
  assert.equal(state.calls.filter((c) => c.method === "POST").length, 0);
  const model = dialog.getByRole("combobox", { name: "Model", exact: true });
  await expect(model).toBeEnabled();
  await model.selectOption({ label: "Other…" });
  await dialog
    .getByRole("textbox", { name: "Model name", exact: true })
    .fill("temporary-model");
  await page
    .locator(".am-quick-sidebar")
    .getByRole("button", { name: "Connect accounts", exact: true })
    .click();
  await page
    .locator(".am-quick-sidebar")
    .getByRole("button", { name: "AI tasks", exact: true })
    .click();
  await page.screenshot({
    path: join(tmpdir(), "firecrab-microvm-task-form-20261031.png"),
    fullPage: false,
  });
  await dialog
    .getByLabel("Task", { exact: true })
    .fill("Review authentication changes");

  await dialog.getByRole("button", { name: "Start task", exact: true }).click();
  await expect(dialog).toHaveCount(0);
  await expect(
    page.getByRole("region", {
      name: "Review authentication changes",
      exact: true,
    }),
  ).toBeVisible();
  const call = state.calls.find((c) => c.method === "POST");
  assert.equal(call.path, "/tasks");
  assert.deepEqual(
    { ...call.body, id: "generated" },
    {
      id: "generated",
      input: "Review authentication changes",
      cli: "codex",
      model: "temporary-model",
      effort: "",
    },
  );
});

test("ending a session requires confirmation and keeps its retained output", async (t) => {
  const { page, state } = await setup(t);
  const panel = page.getByRole("region", { name: "Builder", exact: true });
  await expect(panel.getByRole("log")).toContainText("health endpoint");
  page.once("dialog", (d) => d.dismiss());
  await panel.locator(".am-more > summary").click();
  await panel.getByRole("button", { name: "End session", exact: true }).click();
  assert.equal(
    state.calls.filter((c) => c.path === "/builder/close").length,
    0,
  );
  page.once("dialog", (d) => d.accept());
  await panel.locator(".am-more > summary").click();
  await panel.getByRole("button", { name: "End session", exact: true }).click();
  await expect(panel.getByRole("textbox")).toBeDisabled();
  await expect(panel.getByRole("log")).toContainText("health endpoint");
  assert.equal(
    state.calls.filter((c) => c.path === "/builder/close").length,
    1,
  );
});

test("a different native controller cannot receive agent commands", async (t) => {
  const { page, state } = await setup(t, { mismatch: true });
  await expect(page.locator(".am-worker-count")).toContainText(
    "Checking connection",
  );
  await expect(page.getByRole("alert")).toContainText("does not match");
  await expect(
    page.getByRole("button", { name: "New task", exact: true }),
  ).toBeDisabled();
  const panel = page.getByRole("region", { name: "Builder", exact: true });
  await expect(panel.getByRole("textbox")).toBeDisabled();
  assert.equal(state.streams.length, 0);
  assert.equal(state.calls.filter((c) => c.method === "POST").length, 0);
});

test("a session can be renamed from its menu", async (t) => {
  const { page, state } = await setup(t);
  await openTerminals(page);
  const pane = page.getByRole("region", { name: "Builder", exact: true });
  await pane.getByLabel("Builder session actions", { exact: true }).click();
  await page
    .getByRole("button", { name: "Rename session", exact: true })
    .click();
  const field = pane.getByRole("textbox", { name: "Session name" });
  await expect(field).toHaveValue("Builder");
  await field.press("Escape");
  await expect(field).toHaveCount(0);
  assert.equal(state.calls.filter((c) => c.path.endsWith("/name")).length, 0);
  await pane.getByLabel("Builder session actions", { exact: true }).click();
  await page
    .getByRole("button", { name: "Rename session", exact: true })
    .click();
  await field.fill("  API builder  ");
  await field.press("Enter");
  const renamed = page.getByRole("region", {
    name: "API builder",
    exact: true,
  });
  await expect(
    renamed.getByRole("heading", { name: "API builder" }),
  ).toBeVisible();
  await expect(
    page.locator(".am-agent", { hasText: "API builder" }),
  ).toBeVisible();
  const call = state.calls.find((c) => c.path.endsWith("/name"));
  assert.deepEqual(call.body, { name: "API builder" });
  assert.equal(call.headers["x-firecrab-controller-id"], "native-controller");
});

async function openTerminals(page) {
  await page
    .locator(".am-quick-sidebar")
    .getByRole("button", { name: "AI tasks", exact: true })
    .click();
  await page.getByRole("button", { name: "Terminals", exact: true }).click();
  const session = page
    .locator(".am-terminal-session")
    .filter({ visible: true });
  await expect(session.first()).toBeVisible();
  return session;
}
const resizes = (state) =>
  state.keys.filter((k) => k.type === "terminal.resize").length;

test("a terminal keeps its size while the CLI account is not connected", async (t) => {
  const { page, state } = await setup(t, { authenticated: false });
  await page.setViewportSize({ width: 1440, height: 900 });
  const session = await openTerminals(page);
  await page.waitForTimeout(600);
  const height = async () =>
    Math.round((await session.first().boundingBox()).height);
  const first = await height();
  const sent = resizes(state);
  const box = await session.first().boundingBox();
  await page.mouse.click(box.x + 40, box.y + 40);
  await page.keyboard.type("abc");
  await page.waitForTimeout(600);
  // Fitting the terminal to its box must not grow the box it is measured from.
  assert.ok(first <= 900, `terminal is ${first}px tall in a 900px viewport`);
  assert.equal(await height(), first);
  assert.equal(resizes(state), sent);
});

test("split terminals settle instead of resizing continuously", async (t) => {
  const { page, state } = await setup(t, { authenticated: false });
  await page.setViewportSize({ width: 1440, height: 900 });
  await openTerminals(page);
  for (const agent of await page.locator(".am-agent").all())
    if ((await agent.getAttribute("aria-pressed")) !== "true")
      await agent.click();
  await expect(page.locator(".am-panels.split")).toBeVisible();
  await page.waitForTimeout(800);
  const sent = resizes(state);
  await page.waitForTimeout(1200);
  assert.equal(resizes(state), sent, "split terminals kept sending new sizes");
});

test("dragging terminal output selects it and the system copy shortcut copies it", async (t) => {
  const { page, state } = await setup(t, { authenticated: false });
  await page.setViewportSize({ width: 1440, height: 900 });
  const session = await openTerminals(page);
  await expect(session.first().getByRole("log")).toContainText(
    "health endpoint",
  );
  await page.waitForTimeout(600);
  await page.evaluate(() => {
    window.__copied = null;
    window.addEventListener("copy", (event) => {
      window.__copied = event.clipboardData?.getData("text/plain") ?? null;
    });
  });
  const box = await session.first().locator(".xterm-screen").boundingBox();
  await page.mouse.move(box.x + 2, box.y + 4);
  await page.mouse.down();
  await page.mouse.move(box.x + box.width * 0.6, box.y + 40, { steps: 8 });
  await page.mouse.up();
  await page.waitForTimeout(300);
  await expect(
    session.first().locator(".xterm-selection div").first(),
  ).toBeAttached();
  const shortcut = await page.evaluate(() =>
    /Mac/.test(navigator.platform) ? "Meta+c" : "Control+Insert",
  );
  const inputs = state.keys.filter(
    (key) => key.type === "terminal.input",
  ).length;
  await page.keyboard.press(shortcut);
  await expect
    .poll(() => page.evaluate(() => window.__copied))
    .toContain("codex");
  assert.equal(
    state.keys.filter((key) => key.type === "terminal.input").length,
    inputs,
    "Copy must not send an interrupt to the CLI",
  );
});

test("agent terminals forward raw keys, Unicode, paste, resize and scroll to their own PTY", async (t) => {
  const { page, state } = await setup(t);
  const pane = page.getByRole("region", { name: "Builder", exact: true });
  const input = pane.getByRole("textbox", { name: "Builder terminal input" });
  await expect(input).toBeEnabled();
  await expect(pane.getByRole("log")).toContainText("health endpoint");
  const keys = () =>
    Buffer.concat(
      state.keys
        .filter((v) => v.id === "builder" && v.type === "terminal.input")
        .map((v) => Buffer.from(v.bytes, "base64")),
    ).toString();
  await input.focus();
  await page.keyboard.insertText("한글");
  for (const key of ["ArrowUp", "Tab", "Control+c", "Escape"])
    await input.press(key);
  await expect.poll(keys).toBe("한글\x1b[A\t\x03\x1b");
  state.keys.length = 0;
  await input.evaluate((node) => {
    const clipboardData = new DataTransfer();
    clipboardData.setData("text/plain", "first\nsecond");
    node.dispatchEvent(
      new ClipboardEvent("paste", {
        clipboardData,
        bubbles: true,
        cancelable: true,
      }),
    );
  });
  await expect.poll(keys).toBe("\x1b[200~first\rsecond\x1b[201~");
  state.keys.length = 0;
  const pasted = "한글".repeat(6000) + "\nend";
  await input.evaluate((node, text) => {
    const clipboardData = new DataTransfer();
    clipboardData.setData("text/plain", text);
    node.dispatchEvent(
      new ClipboardEvent("paste", {
        clipboardData,
        bubbles: true,
        cancelable: true,
      }),
    );
  }, pasted);
  await expect
    .poll(keys)
    .toBe("\x1b[200~" + pasted.replace("\n", "\r") + "\x1b[201~");
  assert.equal(
    state.keys.filter((v) => v.type === "terminal.input").length,
    1,
    "A long bracketed paste must reach the CLI as one paste",
  );
  assert.equal(
    state.keys.filter((v) => v.id === "reviewer" && v.type === "terminal.input")
      .length,
    0,
  );
  await page.setViewportSize({ width: 1100, height: 740 });
  await expect
    .poll(
      () =>
        state.keys.filter(
          (v) => v.id === "builder" && v.type === "terminal.resize",
        ).length,
    )
    .toBeGreaterThan(0);
  const terminal = pane.locator(".am-terminal");
  await terminal.hover();
  await page.mouse.wheel(0, -120);
  await expect
    .poll(() =>
      state.keys.some(
        (v) =>
          v.id === "builder" &&
          v.type === "terminal.scroll" &&
          v.direction === "up",
      ),
    )
    .toBe(true);
});

test("terminal reconnect preserves the agent session without replaying input", async (t) => {
  const { page, state } = await setup(t);
  const pane = page.getByRole("region", { name: "Builder", exact: true });
  const input = pane.getByRole("textbox", { name: "Builder terminal input" });
  await expect(input).toBeEnabled();
  await input.pressSequentially("unfinished");
  await expect
    .poll(() => state.keys.filter((v) => v.type === "terminal.input").length)
    .toBe(10);
  const original = await input.elementHandle();
  const before = state.streams.length;
  state.fail = true;
  await page
    .getByRole("button", { name: "Check environment", exact: true })
    .click();
  await expect(input).toBeDisabled();
  state.fail = false;
  await page
    .getByRole("button", { name: "Check environment", exact: true })
    .click();
  await expect(input).toBeEnabled();
  assert.equal(state.streams.length, before);
  assert.equal(await original.evaluate((node) => node.isConnected), true);
  state.streams
    .find((v) => v.id === "builder")
    .socket.close({ code: 1011, reason: "QA disconnect" });
  await expect(input).toBeDisabled();
  await pane.getByRole("button", { name: "Reconnect terminal" }).click();
  await expect(input).toBeEnabled();
  assert.equal(
    state.keys.filter((v) => v.type === "terminal.input").length,
    10,
  );
  assert.equal(state.calls.filter((v) => v.method === "POST").length, 0);
  await expect(pane.getByRole("log")).toContainText("health endpoint");
});

test("VM and CLI selection are explicit and opening a VM creation form starts nothing", async (t) => {
  const { fixture, page, state } = await setup(t, {
    empty: true,
    select: false,
  });
  await expect(
    page.getByRole("button", { name: "Start task", exact: true }),
  ).toHaveCount(0);
  assert.equal(state.calls.length, 0);
  await page.getByRole("button", { name: "New MicroVM", exact: true }).click();
  const form = page.getByRole("region", {
    name: "Workspace setup",
    exact: true,
  });
  await expect(form.getByLabel("Workspace name", { exact: true })).toHaveValue(
    "my-workspace",
  );
  await expect(form).toContainText("Ubuntu 26.04 LTS");
  await expect(form).toContainText("4 vCPU");
  await expect(form).toContainText("8 GiB");
  await expect(form).toContainText("16 GiB");
  await page.screenshot({
    path: join(tmpdir(), "firecrab-quick-start-1440.png"),
  });
  await page.setViewportSize({ width: 390, height: 844 });
  assert.equal(
    await page.evaluate(
      () => document.documentElement.scrollWidth <= innerWidth,
    ),
    true,
  );
  await page.screenshot({
    path: join(tmpdir(), "firecrab-quick-start-390.png"),
  });
  await page
    .getByRole("combobox", { name: "MicroVM", exact: true })
    .selectOption(fixture.state.vms[0].id);
  await expect(
    page.getByRole("button", { name: "Start task", exact: true }),
  ).toHaveCount(0);
  await expect(
    page.getByRole("radio", { name: "Select automatically", exact: true }),
  ).toHaveCount(0);
  assert.equal(state.calls.filter((c) => c.method === "POST").length, 0);
});

test("new workspace settings preselect 4 vCPU, 8 GiB memory and a 16 GiB disk", async (t) => {
  const { page } = await setup(t, { empty: true, select: false });
  await page
    .locator(".am-quick-sidebar")
    .getByRole("button", { name: "Settings", exact: true })
    .click();
  const form = page.getByRole("region", {
    name: "Workspace setup",
    exact: true,
  });
  await expect(form.getByRole("combobox", { name: "vCPU" })).toHaveValue("4");
  await expect(form.getByRole("combobox", { name: "Memory" })).toHaveValue(
    "8192",
  );
  await expect(form.getByRole("spinbutton", { name: "Disk" })).toHaveValue(
    "16",
  );
});

test("a workspace request saved with the old defaults resumes with its own resources", async (t) => {
  const { fixture, page } = await setup(t, { empty: true, select: false });
  const request = {
    id: "0b6f3f43-8a43-4d38-9a39-3f7f43d1c0de",
    name: "older-workspace",
    cpu: 2,
    ram: 4096,
    diskGb: 8,
    microNetworkId: null,
    storageRoot: null,
  };
  fixture.handlers.set(`GET /api/workspace-setups/${request.id}`, ({ send }) =>
    send(200, {
      ...request,
      vmId: "vm-older",
      state: "running",
      phase: "image",
      error: null,
    }),
  );
  await page.evaluate(
    (saved) =>
      localStorage.setItem(
        "firecrab.workspaceSetup.native-controller",
        JSON.stringify(saved),
      ),
    { request, cli: "codex" },
  );
  await page.reload();
  const resources = page
    .getByRole("region", { name: "Workspace setup" })
    .locator(".awc-resources");
  await expect(resources).toContainText("2 vCPU");
  await expect(resources).toContainText("4 GiB");
  await expect(resources).toContainText("8 GiB");
});

test("preparation and VM account connection do not submit a model task", async (t) => {
  const { page, state } = await setup(t, {
    empty: true,
    ready: false,
    authenticated: false,
  });
  await page
    .getByRole("button", { name: "Install selected CLIs", exact: true })
    .click();
  await expect(page.getByRole("status")).toContainText("Installing Codex");
  assert.equal(
    state.calls.filter((c) => c.method === "POST" && c.path === "/tasks")
      .length,
    0,
  );
  assert.deepEqual(state.calls.find((c) => c.path === "/prepare").body, {
    cli: "codex",
  });
  state.preparing = false;
  state.ready = true;
  await page
    .getByRole("button", { name: "Check environment", exact: true })
    .click();
  await page
    .getByRole("button", { name: "Connect Codex account", exact: true })
    .click();
  const login = page.getByRole("region", {
    name: "Codex sign in",
    exact: true,
  });
  await expect(login.getByRole("log")).toContainText("No task has started");
  await expect(login.getByRole("link", { name: "Web VS Code" })).toHaveCount(0);
  assert.equal(
    state.calls.filter((c) => c.method === "POST" && c.path === "/tasks")
      .length,
    0,
  );
  state.authenticated = true;
  await page
    .getByRole("button", { name: "Check environment", exact: true })
    .click();
  await expect(
    page.getByRole("button", { name: "New task", exact: true }),
  ).toBeEnabled();
  assert(state.calls.every((c) => c.endpoint.includes("/microvms/")));
});

test("quick start prepares the default VM and resumes the same job after reload", async (t) => {
  const { fixture, page, state } = await setup(t, {
    empty: true,
    select: false,
  });
  const id = "59ded74d-c9a0-4ec6-a30a-71bb091a6eb3";
  let job;
  fixture.handlers.set("POST /api/workspace-setups", ({ send, body }) => {
    job = { ...body, vmId: id, state: "running", phase: "image", error: null };
    send(202, job);
    fixture.handlers.set(`GET /api/workspace-setups/${body.id}`, ({ send }) =>
      send(200, job),
    );
  });
  await page
    .getByRole("button", { name: "Create workspace", exact: true })
    .click();
  await expect(
    page.getByRole("region", { name: "Workspace setup" }),
  ).toContainText("Working…");
  await page.reload();
  await expect(
    page.getByRole("region", { name: "Workspace setup" }),
  ).toContainText("Working…");
  assert.equal(
    fixture.requests.filter(
      (r) => r.method === "POST" && r.path === "/api/workspace-setups",
    ).length,
    1,
  );
  assert.deepEqual(
    {
      cpu: job.cpu,
      ram: job.ram,
      diskGb: job.diskGb,
      microNetworkId: job.microNetworkId,
      storageRoot: job.storageRoot,
    },
    { cpu: 4, ram: 8192, diskGb: 16, microNetworkId: null, storageRoot: null },
  );
  const row = vm(9, { id, name: job.name, state: "running" });
  fixture.state.vms.push(row);
  fixture.handlers.set(`GET /api/vms/${id}`, ({ send }) => send(200, row));
  job = { ...job, state: "ready", phase: "complete" };
  await expect(
    page.getByRole("combobox", { name: "MicroVM", exact: true }),
  ).toHaveValue(id, { timeout: 15000 });
  await expect(
    page.getByRole("heading", {
      name: "Connect a repository, then choose your AI",
    }),
  ).toBeVisible();
  assert.equal(
    state.calls.filter((c) => c.method === "POST" && c.path === "/tasks")
      .length,
    0,
  );
  assert.equal(
    await page.evaluate(() =>
      localStorage.getItem("firecrab.workspaceSetup.native-controller"),
    ),
    null,
  );
});

test("SSH refusals while the new VM boots stay out of the installation log", async (t) => {
  const { fixture, page } = await setup(t, { empty: true, select: false });
  const id = "6b0f6f7e-1d52-4c1f-9c3e-2f1f4b8c7d10";
  const refusal =
    "MicroVM: Stdio forwarding request failed: Session open refused by peer";
  let refusals = 0;
  let booted = false;
  await page.route(
    `**/__firecrab_resources/api/service/agents/microvms/${id}`,
    async (route) => {
      if (booted) return route.fallback();
      refusals++;
      await route.fulfill({ status: 400, json: { error: refusal } });
    },
  );
  let job;
  fixture.handlers.set("POST /api/workspace-setups", ({ send, body }) => {
    job = { ...body, vmId: id, state: "ready", phase: "complete", error: null };
    send(202, job);
    fixture.handlers.set(`GET /api/workspace-setups/${body.id}`, ({ send }) =>
      send(200, job),
    );
  });
  const row = vm(9, { id, name: "my-workspace", state: "running" });
  fixture.state.vms.push(row);
  fixture.handlers.set(`GET /api/vms/${id}`, ({ send }) => send(200, row));
  await page
    .getByRole("button", { name: "Create workspace", exact: true })
    .click();
  const form = page.getByRole("region", { name: "Workspace setup" });
  await expect(form.locator("details pre")).toContainText(
    "Waiting for the VM's SSH connection.",
  );
  // The second request starts only after the first refusal reached the log.
  await expect.poll(() => refusals).toBeGreaterThan(1);
  const log = await form.locator("details pre").textContent();
  assert.ok(!log.includes("Stdio forwarding"), log);
  booted = true;
  await expect(
    page.getByRole("heading", {
      name: "Connect a repository, then choose your AI",
    }),
  ).toBeVisible({ timeout: 15000 });
});

test("a new workspace installs only base tools and counts the current stage", async (t) => {
  const { fixture, page, state } = await setup(t, {
    empty: true,
    select: false,
    ready: false,
  });
  const id = "0d8f3c55-2a8e-4c1b-9a77-5b2f1e6c4d21";
  const row = vm(12, { id, name: "my-workspace", state: "running" });
  fixture.state.vms.push(row);
  fixture.handlers.set(`GET /api/vms/${id}`, ({ send }) => send(200, row));
  fixture.handlers.set("POST /api/workspace-setups", ({ body, send }) => {
    const job = {
      ...body,
      vmId: id,
      state: "ready",
      phase: "complete",
      error: null,
    };
    send(202, job);
    fixture.handlers.set(`GET /api/workspace-setups/${body.id}`, ({ send }) =>
      send(200, job),
    );
  });
  const form = page.getByRole("region", { name: "Workspace setup" });
  await expect(form.getByRole("radio")).toHaveCount(0);
  await page
    .getByRole("button", { name: "Create workspace", exact: true })
    .click();
  await expect
    .poll(() =>
      state.calls
        .filter((c) => c.method === "POST" && c.path === "/prepare")
        .map((c) => c.body),
    )
    .toEqual([{ cli: "github" }]);
  const stage = form
    .getByRole("listitem")
    .filter({ hasText: "Install base tools" });
  await expect(stage).toHaveAttribute("data-state", "current");
  await expect(stage).toContainText(/Working… [1-9]\d*s/);
  state.preparing = false;
  state.ready = true;
  await expect(
    page.getByRole("heading", {
      name: "Connect a repository, then choose your AI",
    }),
  ).toBeVisible({ timeout: 15000 });
  // No AI was chosen, so this browser keeps no CLI choice for the VM.
  assert.equal(
    await page.evaluate(
      (vmId) =>
        localStorage.getItem(`firecrab.agentCli.native-controller.${vmId}`),
      id,
    ),
    null,
  );
  assert.equal(
    state.calls.filter((c) => c.method === "POST" && c.path === "/prepare")
      .length,
    1,
  );
});

test("screen readers hear each stage status but not the ticking seconds", async (t) => {
  const { fixture, page } = await setup(t, { empty: true, select: false });
  fixture.handlers.set("POST /api/workspace-setups", ({ body, send }) => {
    const job = {
      ...body,
      vmId: "8a2c4e6f-1b3d-4f5a-9c7e-2d4f6a8b0c13",
      state: "running",
      phase: "network",
      error: null,
    };
    send(202, job);
    fixture.handlers.set(`GET /api/workspace-setups/${body.id}`, ({ send }) =>
      send(200, job),
    );
  });
  await page
    .getByRole("button", { name: "Create workspace", exact: true })
    .click();
  const progress = page
    .getByRole("region", { name: "Workspace setup" })
    .getByRole("list");
  await expect(
    progress.getByRole("listitem").filter({ hasText: "Network and storage" }),
  ).toContainText(/Working… [1-9]\d*s/);
  // Text a screen reader announces when it changes: inside a live region that
  // is not turned off, and not hidden from assistive technology.
  const announced = await progress.locator("li small").evaluateAll((items) =>
    items.map((item) => {
      const implicit = {
        alert: "assertive",
        log: "polite",
        status: "polite",
        marquee: "off",
        timer: "off",
      };
      const regions = `[aria-live], ${Object.keys(implicit)
        .map((role) => `[role="${role}"]`)
        .join(", ")}`;
      const walker = document.createTreeWalker(item, NodeFilter.SHOW_TEXT);
      let text = "";
      for (let node = walker.nextNode(); node; node = walker.nextNode()) {
        const region = node.parentElement.closest(regions);
        const live =
          region?.getAttribute("aria-live") ??
          implicit[region?.getAttribute("role")] ??
          "off";
        if (
          live !== "off" &&
          !node.parentElement.closest('[aria-hidden="true"]')
        )
          text += node.textContent;
      }
      return text.trim();
    }),
  );
  assert.deepEqual(announced, [
    "Done",
    "Working…",
    "Waiting",
    "Waiting",
    "Waiting",
  ]);
});

test("a setup saved with an AI choice resumes with base tools only", async (t) => {
  const { fixture, page, state } = await setup(t, {
    empty: true,
    select: false,
    ready: false,
  });
  const id = "5c1f0a8e-7d3b-4e62-b1a9-0f4e2d6c8b37";
  const request = {
    id: "1f4e2d6c-8b37-4a5c-9e0a-7d3b5c1f0a8e",
    name: "older-workspace",
    cpu: 2,
    ram: 4096,
    diskGb: 8,
    microNetworkId: null,
    storageRoot: null,
  };
  const row = vm(13, { id, name: request.name, state: "running" });
  fixture.state.vms.push(row);
  fixture.handlers.set(`GET /api/vms/${id}`, ({ send }) => send(200, row));
  fixture.handlers.set(`GET /api/workspace-setups/${request.id}`, ({ send }) =>
    send(200, {
      ...request,
      vmId: id,
      state: "ready",
      phase: "complete",
      error: null,
    }),
  );
  await page.evaluate(
    (saved) =>
      localStorage.setItem(
        "firecrab.workspaceSetup.native-controller",
        JSON.stringify(saved),
      ),
    { request, cli: "claude" },
  );
  await page.reload();
  await expect
    .poll(() =>
      state.calls
        .filter((c) => c.method === "POST" && c.path === "/prepare")
        .map((c) => c.body),
    )
    .toEqual([{ cli: "github" }]);
  state.preparing = false;
  state.ready = true;
  await expect(
    page.getByRole("heading", {
      name: "Connect a repository, then choose your AI",
    }),
  ).toBeVisible({ timeout: 15000 });
});

test("a task waiting on CLI setup is sent only after the user resumes it", async (t) => {
  const { page, state } = await setup(t);
  state.agents[0].hasPendingTask = true;
  state.agents[0].state = "idle";
  const pane = page.getByRole("region", { name: "Builder", exact: true });
  const send = pane.getByRole("button", {
    name: "Send waiting task",
    exact: true,
  });
  await expect(send).toBeEnabled();
  assert.equal(state.calls.filter((c) => c.path.endsWith("/resume")).length, 0);
  await send.click();
  await expect(send).toHaveCount(0);
  await page.reload();
  await expect(pane).toBeVisible();
  assert.equal(
    state.calls.filter((c) => c.method === "POST" && c.path.endsWith("/resume"))
      .length,
    1,
  );
});

test("a session restored after a VM restart says when its CLI starts a new conversation", async (t) => {
  const { page, state } = await setup(t);
  const pane = page.getByRole("region", { name: "Builder", exact: true });
  await expect(pane).toBeVisible();
  state.agents[0].recovery = "pending";
  state.agents[0].state = "unknown";
  await expect(pane).toContainText(
    "Starting the CLI again after the VM restart",
  );
  state.agents[0].recovery = "fresh";
  state.agents[0].state = "idle";
  await expect(pane).toContainText(
    "The CLI started a new conversation after the VM restart. The earlier one could not be continued.",
  );
  await expect(pane).not.toContainText("Starting the CLI again");
  state.agents[0].recovery = "resumed";
  await expect(pane).not.toContainText("VM restart");
  assert.equal(state.calls.filter((c) => c.method === "POST").length, 0);
});

test("verification stays scoped to its VM and does not publish until the app is ready", async (t) => {
  const { page, state, fixture } = await setup(t);
  const panel = page.getByRole("region", { name: "Reviewer", exact: true });
  await panel.locator(".am-more > summary").click();
  await panel
    .getByRole("button", { name: "Automation and preview", exact: true })
    .click();
  const modal = page.getByRole("dialog", {
    name: "Automation and preview",
    exact: true,
  });
  await expect(
    modal.getByRole("button", { name: "Create test URL", exact: true }),
  ).toBeDisabled();
  assert.equal(state.calls.filter((c) => c.method === "POST").length, 0);
  await modal
    .getByRole("button", { name: "Create workflow", exact: true })
    .click();
  await expect(modal.getByRole("status")).toContainText("firecrab-checks.yml");
  await expect(
    modal.getByRole("button", { name: "Create workflow", exact: true }),
  ).toBeDisabled();
  await modal
    .getByRole("button", { name: "Run verification", exact: true })
    .click();
  await expect(modal.getByRole("status")).toContainText("Running");
  const call = state.calls.find((c) => c.body?.action === "run");
  assert.equal(call.path, "/reviewer/automation");
  assert.equal(call.body.config.security, undefined);
  assert.equal(call.headers["x-firecrab-controller-id"], "native-controller");
  assert.equal(
    fixture.requests.some(
      (r) => r.method === "POST" && r.path === "/api/pipe/quick-tunnels",
    ),
    false,
  );
  await page.screenshot({
    path: join(tmpdir(), "firecrab-automation-en-1440.png"),
  });
  await modal.getByRole("button", { name: "Close", exact: true }).click();
});

test("preview targets only the selected VM port and records an explicit HTTPS check", async (t) => {
  const { page, state, fixture } = await setup(t);
  const panel = page.getByRole("region", { name: "Reviewer", exact: true });
  await panel.locator(".am-more > summary").click();
  await panel
    .getByRole("button", { name: "Automation and preview", exact: true })
    .click();
  const modal = page.getByRole("dialog", {
    name: "Automation and preview",
    exact: true,
  });
  await expect(
    modal.getByRole("button", { name: "Run verification", exact: true }),
  ).toBeEnabled();
  state.automation.run = {
    id: "verified",
    state: "passed",
    phase: "complete",
    exitCode: 0,
    appReady: true,
    config: state.automation.config,
    log: "Verified",
  };
  await modal
    .getByRole("button", { name: "Refresh verification", exact: true })
    .click();
  await expect(
    modal.getByRole("button", { name: "Create test URL", exact: true }),
  ).toBeEnabled();
  await modal
    .getByRole("button", { name: "Create test URL", exact: true })
    .click();
  await expect(
    modal.getByRole("link", { name: "https://qa-preview.trycloudflare.com" }),
  ).toBeVisible();
  const publish = state.calls.find((c) => c.body?.action === "start_preview");
  assert.equal(publish.path, "/reviewer/automation");
  assert.equal(publish.body.target, undefined);
  assert.equal(
    fixture.requests.some(
      (r) => r.method === "POST" && r.path.startsWith("/api/pipe/"),
    ),
    false,
  );
  await modal.getByRole("button", { name: "Check HTTPS", exact: true }).click();
  await expect(
    modal.getByRole("status").filter({ hasText: "HTTPS 200" }),
  ).toBeVisible();
  const call = state.calls.find((c) => c.body?.action === "check_preview");
  assert.equal(call.body.tunnelId, undefined);
  assert.equal(call.body.url, undefined);
  await page.screenshot({
    path: join(tmpdir(), "firecrab-automation-preview-en-1440.png"),
  });
});

test("automation settings fit a Korean mobile viewport", async (t) => {
  const { page } = await setup(t, { locale: "ko", width: 390 });
  const panel = page.getByRole("region", { name: "Reviewer", exact: true });
  await panel.locator(".am-more > summary").click();
  await panel
    .getByRole("button", { name: "자동화·미리보기", exact: true })
    .click();
  const modal = page.getByRole("dialog", {
    name: "자동화·미리보기",
    exact: true,
  });
  await expect(
    modal.getByRole("button", { name: "검증 실행", exact: true }),
  ).toBeVisible();
  await modal.getByText("실행 설정", { exact: true }).click();
  await expect(modal.getByLabel("테스트 명령", { exact: true })).toBeVisible();
  assert.equal(
    await modal.evaluate((el) => el.scrollWidth <= el.clientWidth),
    true,
  );
  await page.screenshot({
    path: join(tmpdir(), "firecrab-automation-ko-390.png"),
  });
});

test("a temporary host status failure keeps the selected VM and task draft mounted", async (t) => {
  const { page, fixture, state } = await setup(t, { empty: true });
  const selectedVm = fixture.state.vms[0].id;
  const task = page.getByRole("textbox", { name: "Task", exact: true });
  await task.fill("Keep this draft while status is unavailable");
  const originalEnvironment = await page
    .locator(".am-environment")
    .elementHandle();
  const originalTask = await task.elementHandle();
  const healthy = fixture.handlers.get("GET /api/host");
  const unavailable = page.waitForResponse(
    (response) =>
      new URL(response.url()).pathname === "/api/host" &&
      response.status() === 503,
  );
  fixture.handlers.set("GET /api/host", ({ send }) =>
    send(503, {
      error: {
        code: "temporarily_unavailable",
        message: "Temporary status failure",
      },
    }),
  );
  await unavailable;
  await expect(
    page.getByRole("link", { name: "Host status unavailable", exact: true }),
  ).toBeVisible();
  await expect(
    page.getByRole("combobox", { name: "MicroVM", exact: true }),
  ).toHaveValue(selectedVm);
  await expect(task).toHaveValue("Keep this draft while status is unavailable");
  assert.equal(
    await originalEnvironment.evaluate((node) => node.isConnected),
    true,
  );
  assert.equal(await originalTask.evaluate((node) => node.isConnected), true);
  await expect(
    page.getByRole("button", { name: "Start task", exact: true }),
  ).toBeDisabled();
  fixture.handlers.set("GET /api/host", healthy);
  await expect(
    page.getByRole("button", { name: "Start task", exact: true }),
  ).toBeEnabled({ timeout: 12000 });
  await expect(task).toHaveValue("Keep this draft while status is unavailable");
  assert.equal(await originalTask.evaluate((node) => node.isConnected), true);
  assert.equal(
    state.calls.some((call) => call.method === "POST"),
    false,
  );
});

test("a delayed older status cannot replace the current task form", async (t) => {
  const { page, fixture, state } = await setup(t, { empty: true });
  const task = page.getByRole("textbox", { name: "Task", exact: true });
  await task.fill("Keep the current authenticated workspace");
  const originalTask = await task.elementHandle();
  const id = fixture.state.vms[0].id;
  let releaseOld, acknowledgeOld;
  const held = new Promise((resolve) => {
    releaseOld = resolve;
  });
  const observed = new Promise((resolve) => {
    acknowledgeOld = resolve;
  });
  let requests = 0;
  await page.route(
    `**/__firecrab_resources/api/service/agents/microvms/${id}`,
    async (route) => {
      const old = requests++ === 0;
      const snapshot = {
        available: true,
        project: state.project,
        github: state.github,
        running: true,
        controllerId: "native-controller",
        vmId: id,
        drivers: [
          { id: "codex", name: "Codex", available: true, authenticated: !old },
        ],
        agents: [],
      };
      if (old) {
        acknowledgeOld();
        await held;
      }
      await route.fulfill({ json: snapshot });
    },
  );
  const refresh = page.getByRole("button", {
    name: "Check environment",
    exact: true,
  });
  await refresh.click();
  await observed;
  const current = page.waitForResponse(
    async (response) =>
      response.url().endsWith(`/microvms/${id}`) &&
      (await response.json()).drivers[0].authenticated,
  );
  await refresh.click();
  await current;
  const late = page.waitForResponse(
    async (response) =>
      response.url().endsWith(`/microvms/${id}`) &&
      !(await response.json()).drivers[0].authenticated,
  );
  releaseOld();
  await late;
  await page.evaluate(
    () =>
      new Promise((resolve) =>
        requestAnimationFrame(() => requestAnimationFrame(resolve)),
      ),
  );
  assert.equal(await originalTask.evaluate((node) => node.isConnected), true);
  await expect(task).toHaveValue("Keep the current authenticated workspace");
  await expect(
    page.getByRole("button", { name: "Start task", exact: true }),
  ).toBeEnabled();
});

for (const hash of [
  "#/ai-sandbox",
  "#/ai-sandbox?view=models&project=legacy-project",
])
  test(`Sandbox uses MicroVM tasks without a separate project workflow at ${hash}`, async (t) => {
    const { page, fixture, state } = await setup(t, { hash, empty: true });
    await expect(
      page.getByRole("heading", {
        name: "What shall we work on?",
        exact: true,
      }),
    ).toBeVisible();
    await expect(
      page.getByRole("combobox", { name: "MicroVM", exact: true }),
    ).toHaveValue(fixture.state.vms[0].id);
    for (const name of [
      "Model tasks",
      "New project",
      "Project settings",
      "Workspace options",
    ])
      await expect(page.getByRole("button", { name, exact: true })).toHaveCount(
        0,
      );
    await page
      .getByRole("textbox", { name: "Task", exact: true })
      .fill("Inspect this repository");
    await expect(
      page.getByRole("button", { name: "Start task", exact: true }),
    ).toBeEnabled();
    assert.equal(state.calls.filter((c) => c.method === "POST").length, 0);
    assert.equal(
      fixture.requests.filter(
        (r) =>
          r.path.startsWith("/api/ai-sandbox") ||
          r.path.startsWith("/api/pipe/ai"),
      ).length,
      0,
    );
  });

test("GitHub AUTH shows a browser device code without creating a coding agent and survives reload", async (t) => {
  const { page, state } = await setup(t, {
    empty: true,
    authenticated: false,
    project: false,
  });
  const auth = page.locator(".am-github-auth");
  await page
    .getByRole("button", { name: "Connect with GitHub AUTH", exact: true })
    .click();
  await expect(page.getByText("AB12-CD34", { exact: true })).toBeVisible();
  const link = page.getByRole("link", { name: "Authorize on GitHub" });
  await expect(link).toHaveAttribute("href", "https://github.com/login/device");
  assert.equal(state.agents.length, 0);
  assert.equal(state.calls.filter((c) => c.method === "POST").length, 1);
  await page.reload();
  await expect(page.getByText("AB12-CD34", { exact: true })).toBeVisible();
  assert.equal(
    state.calls.filter((c) => c.path === "/github" && c.method === "POST")
      .length,
    1,
  );
  state.github = { state: "connected" };
  await expect(
    page.getByText("Connected in this VM", { exact: true }),
  ).toBeVisible({ timeout: 10000 });
  await expect(
    page.getByRole("combobox", { name: "Your GitHub repositories" }),
  ).toBeVisible();
  assert.equal(state.agents.length, 0);
  assert.equal(await auth.count(), 0);
});

test("the new GitHub repository dialog keeps its padding and README option inside", async (t) => {
  const { page } = await setup(t, {
    empty: true,
    project: false,
    github: { state: "connected" },
  });
  await page
    .getByRole("button", { name: "New repository", exact: true })
    .click();
  const dialog = page.getByRole("dialog", { name: "Create GitHub repository" });
  await expect(dialog).toBeVisible();
  await dialog.screenshot({
    path: join(tmpdir(), "firecrab-repository-create.png"),
  });
  const m = await dialog.evaluate((node) => {
    const box = (el) => el.getBoundingClientRect();
    const d = box(node);
    const label = node.querySelector("label:has(input[type=checkbox])");
    const check = box(label.querySelector("input"));
    return {
      headingInset: box(node.querySelector("h2")).left - d.left,
      submitInset: d.right - box(node.querySelector("footer .primary")).right,
      checkbox: [check.width, check.height],
      labelOverflow: label.scrollWidth - label.clientWidth,
      labelRightGap: d.right - box(label).right,
    };
  });
  const detail = JSON.stringify(m);
  assert.ok(m.headingInset >= 20, detail);
  assert.ok(m.submitInset >= 20, detail);
  assert.ok(
    m.checkbox.every((side) => side <= 24),
    detail,
  );
  assert.ok(m.labelOverflow <= 0 && m.labelRightGap >= 20, detail);
});

test("GitHub authentication tools can be prepared before selecting any coding CLI", async (t) => {
  const { page, state } = await setup(t, {
    empty: true,
    ready: false,
    selectCli: false,
    authenticated: false,
    project: false,
  });
  await expect(
    page.getByRole("checkbox", { name: "Codex", exact: true }),
  ).not.toBeChecked();
  await page
    .getByRole("button", { name: "Prepare GitHub AUTH", exact: true })
    .click();
  assert.deepEqual(state.calls.find((c) => c.path === "/prepare").body, {
    cli: "github",
  });
  assert.equal(state.agents.length, 0);
});

test("a signed-in CLI starts tasks without a choice saved in this browser", async (t) => {
  // The choice lives in localStorage, which another origin or a cleared
  // browser does not have. The VM still reports which CLI is ready.
  const { page } = await setup(t, { selectCli: false });
  await page
    .locator(".am-quick-sidebar")
    .getByRole("button", { name: "AI tasks", exact: true })
    .click();
  await expect(
    page.getByText("Install a coding CLI in Connect accounts to start coding."),
  ).toHaveCount(0);
  await expect(page.locator(".am-quick-notice")).toHaveCount(0);
  await page
    .locator(".am-quick-sidebar")
    .getByRole("button", { name: "Connect accounts", exact: true })
    .click();
  await expect(
    page.getByRole("checkbox", { name: "Codex", exact: true }),
  ).toBeChecked();
});

test("One VM repository is selected after AUTH and reused by new tasks", async (t) => {
  const { page, state } = await setup(t, { empty: true, project: false });
  await page
    .locator(".am-quick-sidebar")
    .getByRole("button", { name: "AI tasks", exact: true })
    .click();
  await page
    .getByLabel("Task", { exact: true })
    .fill("Inspect the connected repository");
  await expect(
    page.getByRole("button", { name: "Start task", exact: true }),
  ).toBeDisabled();
  await page
    .locator(".am-quick-sidebar")
    .getByRole("button", { name: "Connect accounts", exact: true })
    .click();
  await page
    .getByRole("combobox", { name: "Your GitHub repositories" })
    .selectOption("example/private-project");
  await page
    .getByRole("button", { name: "Connect repository", exact: true })
    .click();
  await expect(
    page.getByText("example/private-project", { exact: true }),
  ).toBeVisible();
  await page
    .locator(".am-quick-sidebar")
    .getByRole("button", { name: "AI tasks", exact: true })
    .click();
  await page.getByRole("button", { name: "Start task", exact: true }).click();
  const task = state.calls.find((c) => c.path === "/tasks");
  assert.equal(task.body.repository, undefined);
  assert.equal(task.body.branch, undefined);
  assert.equal(state.agents[0].cwd, "/workspace/firecrab/project");
  await page.reload();
  await expect(
    page.getByText("example/private-project", { exact: true }),
  ).toBeVisible();
  assert.equal(
    state.calls.filter((c) => c.path === "/project" && c.method === "POST")
      .length,
    1,
  );
});

test("Repository search narrows a long list without changing the chosen repository", async (t) => {
  const { page, state } = await setup(t, { empty: true, project: false });
  state.repositories = [
    { name: "example/private-project", private: true, archived: false },
    { name: "example/Website", private: false, archived: false },
    { name: "example-org/web-archive", private: false, archived: true },
    ...Array.from({ length: 150 }, (_, i) => ({
      name: `example-org/service-${String(i + 1).padStart(3, "0")}`,
      private: false,
      archived: false,
    })),
  ];
  await page
    .getByRole("button", { name: "Reload repositories", exact: true })
    .click();
  const list = page.getByRole("combobox", { name: "Your GitHub repositories" });
  const search = page.getByRole("searchbox", {
    name: "Search repositories",
    exact: true,
  });
  const listed = () =>
    list.evaluate((select) =>
      [...select.options].map((option) => option.value).filter(Boolean),
    );
  await expect.poll(listed).toHaveLength(153);
  await expect(search).toHaveAttribute("placeholder", "Search by name");
  // Case-insensitive, anywhere in owner/name, past the first 100 rows.
  await search.fill("SERVICE-150");
  await expect.poll(listed).toEqual(["example-org/service-150"]);
  await search.fill("org/web");
  await expect.poll(listed).toEqual(["example-org/web-archive"]);
  await search.fill("web");
  await expect
    .poll(listed)
    .toEqual(["example/Website", "example-org/web-archive"]);
  await list.selectOption("example/Website");
  // A search that hides the chosen repository keeps it chosen and listed.
  await search.fill("missing");
  await expect(
    page.getByText("No matching repositories. Enter an address instead.", {
      exact: true,
    }),
  ).toBeVisible();
  await expect(list).toHaveValue("example/Website");
  await expect.poll(listed).toEqual(["example/Website"]);
  // Enter finishes a search; it does not connect the chosen repository.
  await search.press("Enter");
  await search.fill("");
  await expect.poll(listed).toHaveLength(153);
  await expect(page.getByText("No matching repositories.")).toHaveCount(0);
  const connects = () =>
    state.calls.filter((c) => c.path === "/project" && c.method === "POST");
  assert.equal(connects().length, 0);
  await page
    .getByRole("button", { name: "Connect repository", exact: true })
    .click();
  await expect
    .poll(() => connects()[0]?.body)
    .toEqual({ repository: "example/Website", branch: "" });
});

test("A different controller cannot start GitHub AUTH or bind a repository", async (t) => {
  const { page, state } = await setup(t, {
    empty: true,
    mismatch: true,
    authenticated: false,
    project: false,
  });
  await expect(
    page.getByRole("button", { name: "Connect with GitHub AUTH", exact: true }),
  ).toBeDisabled();
  await page.locator(".am-repository-alternative > summary").click();
  await expect(
    page.getByRole("button", { name: "Connect repository", exact: true }),
  ).toBeDisabled();
  assert.equal(state.calls.filter((c) => c.method === "POST").length, 0);
});

for (const width of [1440, 390]) {
  test(`GitHub setup stays compact and usable at ${width}px`, async (t) => {
    const { page, state } = await setup(t, {
      empty: true,
      project: false,
      authenticated: false,
      width,
      locale: "ko",
      github: {
        state: "pending",
        userCode: "AB12-CD34",
        verificationUri: "https://github.com/login/device",
      },
    });
    await expect(page.getByText("AB12-CD34", { exact: true })).toBeVisible();
    const panel = page.locator(".am-vm-repository");
    const box = await panel.boundingBox();
    assert(box.width <= 682);
    await page.screenshot({
      path: join(tmpdir(), `firecrab-auth-design-pending-${width}.png`),
      fullPage: false,
    });
    assert(
      box.height < 430,
      JSON.stringify(
        await panel.evaluate((el) => ({
          height: el.getBoundingClientRect().height,
          children: [...el.children].map((n) => ({
            class: n.className,
            height: n.getBoundingClientRect().height,
            padding: getComputedStyle(n).padding,
            display: getComputedStyle(n).display,
          })),
        })),
      ),
    );
    assert(
      await page.evaluate(
        () => document.documentElement.scrollWidth <= innerWidth,
      ),
    );
    await expect(
      page.getByRole("link", { name: "GitHub에서 인증", exact: true }),
    ).toHaveAttribute("href", "https://github.com/login/device");
    await expect(page.getByLabel("저장소 주소", { exact: true })).toBeHidden();
    await page.locator(".am-repository-alternative > summary").click();
    await expect(page.getByLabel("저장소 주소", { exact: true })).toBeVisible();
    assert.equal(state.calls.filter((c) => c.method === "POST").length, 0);
    await page.locator(".am-repository-alternative > summary").click();
    await page.screenshot({
      path: join(tmpdir(), `firecrab-auth-design-pending-${width}.png`),
      fullPage: false,
    });
  });
}

test("Connected repository collapses to a source row and keeps terminal room", async (t) => {
  const { page } = await setup(t, { locale: "ko" });
  const panel = page.locator(".am-vm-repository");
  await expect(panel).toHaveClass(/is-ready/);
  assert((await panel.boundingBox()).height < 70);
  assert(
    (
      await page
        .getByRole("region", { name: "Builder", exact: true })
        .boundingBox()
    ).height > 380,
  );
  await expect(page.locator(".am-github-auth")).toHaveCount(0);
  await page.screenshot({
    path: join(tmpdir(), "firecrab-auth-design-connected.png"),
    fullPage: false,
  });
});

test("A failed VM connection keeps the source row and hides technical errors until opened", async (t) => {
  const { page, state } = await setup(t, { empty: true });
  await page
    .getByRole("textbox", { name: "Task", exact: true })
    .fill("Keep this task draft");
  state.fail = true;
  await page
    .getByRole("button", { name: "Check environment", exact: true })
    .click();
  const failure = page.locator(".am-connection-error");
  await expect(failure).toContainText("Could not connect to this MicroVM");
  await expect(
    page.getByText("VM connection unavailable", { exact: true }),
  ).toBeVisible();
  await expect(page.locator(".am-vm-repository")).toBeVisible();
  await expect(
    page.getByRole("button", { name: "Start task", exact: true }),
  ).toBeDisabled();
  await expect(failure.locator("code")).toBeHidden();
  await failure.locator("summary").click();
  await expect(failure.locator("code")).toContainText(
    "Native runtime unavailable",
  );
  await expect(
    page.getByRole("textbox", { name: "Task", exact: true }),
  ).toHaveValue("Keep this task draft");
});

test("the task page browses the VM project folders read-only", async (t) => {
  // The panel docks open beside the tasks from 1600px.
  const { page, state } = await setup(t, { view: "board", width: 1600 });
  const panel = page.getByRole("complementary", {
    name: "Project files",
    exact: true,
  });
  await expect(panel).toContainText("example/project");
  await expect(panel).toContainText("main");
  await expect(panel).toContainText("/workspace/firecrab/project");
  const item = (name) => panel.getByRole("button", { name, exact: true });
  await expect(item("src")).toHaveAttribute("aria-expanded", "false");
  await expect(item("README.md")).toBeVisible();
  assert.deepEqual(await panel.locator(".am-file-name").allTextContents(), [
    "docs",
    "src",
    "README.md",
    "shared",
  ]);
  // A symlink is listed but never opened as a folder.
  await expect(item("shared")).not.toHaveAttribute("aria-expanded");
  assert.deepEqual(state.fileCalls, [""]);

  await item("src").click();
  await expect(item("src")).toHaveAttribute("aria-expanded", "true");
  await expect(item("main.ts")).toBeVisible();
  assert.deepEqual(state.fileCalls, ["", "src"]);
  await item("src").click();
  await expect(item("main.ts")).toHaveCount(0);
  await item("src").click();
  await expect(item("main.ts")).toBeVisible();
  assert.deepEqual(state.fileCalls, ["", "src"], "opened folders are cached");

  await item("components").click();
  await expect(item("App.tsx")).toBeVisible();
  await expect(panel).toContainText("Some items are not shown.");
  await item("docs").click();
  await expect(panel).toContainText("This folder is empty.");

  await item("main.ts").click();
  await expect(item("main.ts")).toHaveAttribute("aria-current", "true");
  await expect(item("README.md")).not.toHaveAttribute("aria-current");
  await item("README.md").click();
  await expect(item("README.md")).toHaveAttribute("aria-current", "true");
  await expect(item("main.ts")).not.toHaveAttribute("aria-current");

  // The tree follows the VM only when asked, never on the status poll.
  state.files[""].entries.push({ name: "CHANGELOG.md", kind: "file" });
  await page.waitForTimeout(3000);
  await expect(item("CHANGELOG.md")).toHaveCount(0);
  state.fileCalls.length = 0;
  await panel
    .getByRole("button", { name: "Refresh files", exact: true })
    .click();
  await expect(item("CHANGELOG.md")).toBeVisible();
  assert.deepEqual([...state.fileCalls].sort(), [
    "",
    "docs",
    "src",
    "src/components",
  ]);
  await expect(item("README.md")).toHaveAttribute("aria-current", "true");
  await expect(item("App.tsx")).toBeVisible();
  assert.equal(state.calls.filter((c) => c.method === "POST").length, 0);
});

test("project folders show loading and error states", async (t) => {
  const { page, state } = await setup(t, {
    view: "board",
    locale: "ko",
    width: 1600,
  });
  const panel = page.getByRole("complementary", {
    name: "프로젝트 파일",
    exact: true,
  });
  const item = (name) => panel.getByRole("button", { name, exact: true });
  await expect(item("src")).toBeVisible();
  let release;
  state.filesGate = new Promise((resolve) => (release = resolve));
  await item("src").click();
  await expect(panel.getByRole("status")).toHaveText(
    "파일 목록을 불러오는 중…",
  );
  release();
  state.filesGate = null;
  await expect(item("main.ts")).toBeVisible();
  await expect(panel.getByRole("status")).toHaveCount(0);

  delete state.files.docs;
  await item("docs").click();
  await expect(panel.getByRole("alert")).toContainText(
    "This folder no longer exists.",
  );
  await expect(item("main.ts")).toBeVisible();

  delete state.files[""];
  await panel
    .getByRole("button", { name: "파일 새로고침", exact: true })
    .click();
  await expect(panel.getByRole("alert").first()).toContainText(
    "파일 목록을 불러오지 못했어요.",
  );
  await expect(item("src")).toHaveCount(0);
});

for (const width of [1600, 1440, 1100, 390]) {
  test(`the project folder panel keeps the task area usable at ${width}px`, async (t) => {
    const { page, state } = await setup(t, {
      width,
      locale: width === 390 ? "ko" : "en",
    });
    await page.setViewportSize({ width, height: 760 });
    const en = width !== 390;
    state.files[""].entries.push(
      ...Array.from({ length: 80 }, (_, i) => ({
        name: `file-${String(i).padStart(2, "0")}.txt`,
        kind: "file",
      })),
    );
    const panel = page.getByRole("complementary", {
      name: en ? "Project files" : "프로젝트 파일",
      exact: true,
    });
    const show = panel.getByRole("button", {
      name: en ? "Show project files" : "프로젝트 파일 보기",
      exact: true,
    });
    const hide = panel.getByRole("button", {
      name: en ? "Hide project files" : "프로젝트 파일 숨기기",
      exact: true,
    });
    const list = panel.locator(".am-file-tree");
    const workflow = page.locator(".am-workflow");
    const fits = () =>
      page.evaluate(() => ({
        below: document.scrollingElement.scrollHeight - innerHeight,
        right: document.documentElement.scrollWidth - innerWidth,
      }));
    const docked = width >= 1600;
    if (width === 1440) {
      // A saved open choice docks the panel only from 1600px.
      await page.evaluate(() =>
        localStorage.setItem("firecrab.agentFiles.open", "open"),
      );
      await page.reload();
    }
    if (docked) {
      await expect(list).toBeVisible();
      const side = await panel.boundingBox();
      const work = await workflow.boundingBox();
      assert(side.x + side.width <= work.x + 1, "the panel sits left of tasks");
      assert(work.width >= 600, `tasks keep ${work.width}px`);
      await page.reload();
      await expect(list).toBeVisible();
    } else {
      // Smaller screens start with the panel closed to keep the tasks wide.
      await expect(show).toBeVisible();
      await expect(list).toBeHidden();
      await show.click();
      await expect(list).toBeVisible();
    }
    await expect(
      panel.getByRole("button", { name: "file-79.txt", exact: true }),
    ).toBeAttached();
    assert(
      await list.evaluate((el) => el.scrollHeight > el.clientHeight),
      "the folder list scrolls inside its panel",
    );
    assert.deepEqual(await fits(), { below: 0, right: 0 });
    await page.screenshot({
      path: join(tmpdir(), `firecrab-agent-files-${width}.png`),
      fullPage: false,
    });
    const before = await workflow.boundingBox();
    await hide.click();
    await expect(list).toBeHidden();
    await expect(show).toBeVisible();
    const after = await workflow.boundingBox();
    assert(after.width >= before.width, "closing never narrows the tasks");
    assert.deepEqual(await fits(), { below: 0, right: 0 });
    if (docked) {
      assert(after.width > before.width + 150);
      await page.reload();
      await expect(show).toBeVisible();
      await expect(list).toBeHidden();
    }
    if (!docked && width > 700) {
      // The panel over the tasks closes with Escape or a click beside it.
      await show.click();
      await expect(hide).toBeFocused();
      await page.keyboard.press("Escape");
      await expect(list).toBeHidden();
      await expect(show).toBeFocused();
      await show.click();
      await panel.getByRole("button", { name: "src", exact: true }).click();
      await expect(list).toBeVisible();
      await page.locator(".am-quick-sidebar h2").click();
      await expect(list).toBeHidden();
    }
  });
}

for (const [width, locale] of [
  [1440, "en"],
  [390, "ko"],
]) {
  test(`the task board follows parallel CLI work at ${width}px in ${locale}`, async (t) => {
    const { page, state } = await setup(t, { width, locale, view: "board" });
    const board = page.getByRole("region", {
      name: locale === "ko" ? "작업 보드" : "Task board",
      exact: true,
    });
    const working = board.getByRole("region", {
      name: locale === "ko" ? "실행 중" : "Working",
      exact: true,
    });
    const attention = board.getByRole("region", {
      name: locale === "ko" ? "입력·확인 필요" : "Needs attention",
      exact: true,
    });
    const done = board.getByRole("region", {
      name: locale === "ko" ? "완료" : "Done",
      exact: true,
    });
    await expect(board).toBeVisible();
    await expect(
      page.getByRole("button", {
        name: locale === "ko" ? "보드" : "Board",
        exact: true,
      }),
    ).toHaveAttribute("aria-pressed", "true");
    await expect(working.locator('[data-task-id="builder"]')).toBeVisible();
    await expect(attention.locator('[data-task-id="reviewer"]')).toBeVisible();
    await expect(
      working.locator('[data-agent-kind="codex"] img'),
    ).toBeVisible();
    await expect(
      attention.locator('[data-agent-kind="claude"] img'),
    ).toBeVisible();
    state.agents.find((agent) => agent.id === "reviewer").state = "working";
    await expect(working.locator('[data-task-id="reviewer"]')).toBeVisible();
    await expect(page.locator(".am-worker-count")).toContainText(
      locale === "ko" ? "에이전트 2개 실행 중" : "2 agents working",
    );
    state.agents.find((agent) => agent.id === "builder").state = "done";
    await expect(done.locator('[data-task-id="builder"]')).toBeVisible();
    await expect(working.locator('[data-task-id="builder"]')).toHaveCount(0);
    assert.equal(
      state.calls.filter((call) => call.method === "POST").length,
      0,
    );
    assert(
      await page.evaluate(
        () => document.documentElement.scrollWidth <= innerWidth,
      ),
    );
    await page.screenshot({
      path: join(tmpdir(), `firecrab-agent-board-${locale}-${width}.png`),
      fullPage: false,
    });
    await working.locator('[data-task-id="reviewer"]').click();
    const pane = page.getByRole("region", { name: "Reviewer", exact: true });
    await expect(pane.getByRole("log")).toBeVisible();
    const streams = state.streams.length;
    await page
      .getByRole("button", {
        name: locale === "ko" ? "보드" : "Board",
        exact: true,
      })
      .click();
    await expect(board).toBeVisible();
    await page
      .getByRole("button", {
        name: locale === "ko" ? "터미널" : "Terminals",
        exact: true,
      })
      .click();
    await expect(pane.getByRole("log")).toBeVisible();
    assert.equal(
      state.streams.length,
      streams,
      "Changing views must keep the existing PTY connection",
    );
    await page.reload();
    await expect(pane.getByRole("log")).toBeVisible();
    assert.equal(
      state.calls.filter((call) => call.method === "POST").length,
      0,
    );
  });
}

test("the board starts one CLI only after submitting a task", async (t) => {
  const { page, state } = await setup(t, { empty: true, view: "board" });
  const board = page.getByRole("region", { name: "Task board", exact: true });
  await expect(board).toBeVisible();
  await expect(board.locator("[data-task-id]")).toHaveCount(0);
  assert.equal(state.calls.filter((call) => call.method === "POST").length, 0);
  const form = page.locator(".am-inline-task");
  await form
    .getByLabel("Task", { exact: true })
    .fill("Build the account settings");
  await form.getByRole("button", { name: "Start task", exact: true }).click();
  await expect(
    board.getByRole("button", { name: /Build the account settings/ }),
  ).toBeVisible();
  assert.equal(state.calls.filter((call) => call.method === "POST").length, 1);
  assert.equal(
    state.calls.find((call) => call.method === "POST").path,
    "/tasks",
  );
  await page.reload();
  await expect(
    board.getByRole("button", { name: /Build the account settings/ }),
  ).toBeVisible();
  assert.equal(state.calls.filter((call) => call.method === "POST").length, 1);
});

test("the board distinguishes undelivered work from completion and account sessions", async (t) => {
  const { page, state } = await setup(t, { view: "board" });
  state.agents = [
    {
      ...session("waiting", "Prepare the feature", "done"),
      hasPendingTask: true,
    },
    {
      ...session("uncertain", "Check delivery", "working"),
      taskDeliveryUncertain: true,
    },
    { ...session("login", "Codex sign in", "working"), role: "authentication" },
  ];
  const board = page.getByRole("region", { name: "Task board", exact: true });
  await expect(
    board
      .getByRole("region", { name: "Waiting", exact: true })
      .locator('[data-task-id="waiting"]'),
  ).toContainText("Waiting for CLI setup");
  await expect(
    board
      .getByRole("region", { name: "Needs attention", exact: true })
      .locator('[data-task-id="uncertain"]'),
  ).toContainText("Check task delivery");
  await expect(
    board
      .getByRole("region", { name: "Done", exact: true })
      .locator("[data-task-id]"),
  ).toHaveCount(0);
  await expect(board.locator('[data-task-id="login"]')).toHaveCount(0);
  await expect(page.locator(".am-worker-count")).toContainText(
    "0 agents working",
  );
  await expect(page.locator(".am-auth-sessions")).toContainText(
    "Codex sign in",
  );
  assert.equal(state.calls.filter((call) => call.method === "POST").length, 0);
});

for (const [width, locale] of [
  [1440, "en"],
  [390, "ko"],
]) {
  test(`board cards show each session's latest input and response at ${width}px in ${locale}`, async (t) => {
    const ko = locale === "ko";
    const { page, state } = await setup(t, { width, locale, view: "board" });
    const board = page.getByRole("region", {
      name: ko ? "작업 보드" : "Task board",
      exact: true,
    });
    const builder = board.locator('[data-task-id="builder"]');
    const reviewer = board.locator('[data-task-id="reviewer"]');
    await expect(builder).toContainText(
      ko ? "아직 메시지가 없어요" : "No messages yet",
    );
    // Messages typed in the terminal view reach the board through the CLI transcript.
    const reply = "Added GET /health with a focused test. ".repeat(20);
    state.previews = [
      { id: "builder", input: "Add a health endpoint", response: reply },
      { id: "reviewer", input: "Review the API changes", response: null },
    ];
    await expect(
      builder.getByText(ko ? "입력" : "Input", { exact: true }),
    ).toBeVisible();
    await expect(builder).toContainText("Add a health endpoint");
    await expect(
      builder.getByText(ko ? "응답" : "Response", { exact: true }),
    ).toBeVisible();
    await expect(builder).toContainText(
      "Added GET /health with a focused test.",
    );
    await expect(reviewer).toContainText("Review the API changes");
    await expect(reviewer).toContainText(
      ko ? "응답을 기다리고 있어요" : "Waiting for a response",
    );
    const response = builder.locator(".am-board-card-text").last();
    assert(
      await response.evaluate((el) => el.scrollHeight > el.clientHeight + 1),
      "A long response is clamped to a few lines",
    );
    assert((await builder.boundingBox()).height < 340);
    assert(
      await page.evaluate(
        () => document.documentElement.scrollWidth <= innerWidth,
      ),
    );
    assert(
      state.calls.some(
        (call) => call.method === "GET" && call.path === "/previews",
      ),
    );
    assert.equal(
      state.calls.filter((call) => call.method === "POST").length,
      0,
    );
  });
}

test("a board task can call Claude without changing the VM's selected Codex environment", async (t) => {
  const { page, state } = await setup(t, { view: "board" });
  await page.getByRole("button", { name: "New task", exact: true }).click();
  const dialog = page.getByRole("dialog", { name: "New task", exact: true });
  await dialog
    .getByRole("radio", { name: "Claude Code for this task", exact: true })
    .check();
  await dialog
    .getByRole("textbox", { name: "Task", exact: true })
    .fill("Review the API changes");
  await dialog.getByRole("button", { name: "Start task", exact: true }).click();
  const task = page
    .getByRole("region", { name: "Task board", exact: true })
    .getByRole("button", { name: /Review the API changes/ });
  await expect(task.locator('[data-agent-kind="claude"]')).toBeVisible();
  await page.getByRole("button", { name: "New task", exact: true }).click();
  await expect(
    dialog.getByRole("radio", { name: "Codex for this task", exact: true }),
  ).toBeChecked();
  const calls = state.calls.filter((call) => call.method === "POST");
  assert.equal(calls.length, 1);
  assert.equal(calls[0].path, "/tasks");
  assert.equal(calls[0].body.cli, "claude");
});

for (const locale of ["en", "ko"])
  test(`each task shows the model and reasoning effort it runs with in ${locale}`, async (t) => {
    const { page, state } = await setup(t, { locale, view: "board" });
    const ko = locale === "ko";
    // Sessions that name neither value run on the CLI's own defaults.
    const unknown = ko ? "기본값 · 기본값" : "default · default";
    const board = page.getByRole("region", {
      name: ko ? "작업 보드" : "Task board",
      exact: true,
    });
    await expect(
      board.locator('[data-task-id="builder"] .am-board-card-model'),
    ).toHaveText(unknown);
    await page
      .getByRole("button", { name: ko ? "새 작업" : "New task", exact: true })
      .click();
    const dialog = page.getByRole("dialog", {
      name: ko ? "새 작업" : "New task",
      exact: true,
    });
    const effort = dialog.getByRole("combobox", {
      name: ko ? "추론 강도" : "Effort",
      exact: true,
    });
    await expect(effort).toHaveValue("");
    assert.deepEqual(
      await effort
        .locator("option")
        .evaluateAll((options) => options.map((option) => option.value)),
      ["", "low", "medium", "high", "xhigh", "max"],
    );
    await dialog
      .getByRole("combobox", { name: ko ? "모델" : "Model", exact: true })
      .selectOption("sample-mini");
    await effort.selectOption("high");
    await dialog
      .getByRole("textbox", { name: ko ? "작업" : "Task", exact: true })
      .fill("Tune the cache");
    await dialog
      .getByRole("button", {
        name: ko ? "작업 시작" : "Start task",
        exact: true,
      })
      .click();
    const card = board.getByRole("button", { name: /Tune the cache/ });
    await expect(card.locator(".am-board-card-model")).toHaveText(
      "sample-mini · high",
    );
    const call = state.calls.find((c) => c.method === "POST");
    assert.equal(call.path, "/tasks");
    assert.equal(call.body.model, "sample-mini");
    assert.equal(call.body.effort, "high");
    await card.click();
    await expect(
      page
        .getByRole("region", { name: "Tune the cache", exact: true })
        .locator(".am-pane-heading-copy > span"),
    ).toHaveText("Codex · sample-mini · high");
    const row = (name) =>
      page
        .locator(".am-agent-list .am-agent")
        .filter({ hasText: name })
        .locator(".am-agent-model");
    await expect(row("Tune the cache")).toHaveText("sample-mini · high");
    await expect(row("Builder")).toHaveText(unknown);
  });

const optionLabels = (select) =>
  select
    .locator("option")
    .evaluateAll((options) => options.map((option) => option.textContent));
async function openNewTask(page) {
  await page.getByRole("button", { name: "New task", exact: true }).click();
  const dialog = page.getByRole("dialog", { name: "New task", exact: true });
  return {
    dialog,
    model: dialog.getByRole("combobox", { name: "Model", exact: true }),
    effort: dialog.getByRole("combobox", { name: "Effort", exact: true }),
    cli: (name) =>
      dialog
        .getByRole("radio", { name: `${name} for this task`, exact: true })
        .check(),
    start: async (input) => {
      await dialog
        .getByRole("textbox", { name: "Task", exact: true })
        .fill(input);
      await dialog
        .getByRole("button", { name: "Start task", exact: true })
        .click();
      await expect(dialog).toHaveCount(0);
    },
  };
}
const taskRequest = (state) => {
  const call = state.calls.find((c) => c.method === "POST");
  assert.equal(call.path, "/tasks");
  const { cli, model, effort } = call.body;
  return { cli, model, effort };
};

test("New task offers each CLI's own models and efforts without opening anything", async (t) => {
  const { page, state } = await setup(t, { view: "board" });
  const { dialog, model, effort, cli, start } = await openNewTask(page);
  await expect(model).toBeVisible();
  await expect(effort).toBeVisible();
  await expect(dialog.locator("details")).toHaveCount(0);
  // Codex lists what the VM's own Codex offers.
  await expect
    .poll(() => optionLabels(model))
    .toEqual(["CLI default", "Sample Pro", "Sample Mini", "Other…"]);
  assert.deepEqual(await optionLabels(effort), [
    "CLI default",
    "low",
    "medium",
    "high",
    "xhigh",
    "max",
  ]);
  assert.equal(state.calls.filter((c) => c.path === "/codex/models").length, 1);
  await model.selectOption("sample-mini");
  await effort.selectOption("high");
  await cli("Claude Code");
  await expect(model).toHaveValue("");
  await expect(effort).toHaveValue("");
  assert.deepEqual(await optionLabels(model), [
    "CLI default",
    "fable",
    "opus",
    "sonnet",
    "Other…",
  ]);
  const typed = dialog.getByRole("textbox", {
    name: "Model name",
    exact: true,
  });
  await expect(typed).toHaveCount(0);
  await model.selectOption({ label: "Other…" });
  await typed.fill("claude-sample-2");
  // A new CLI starts again from its defaults, typed names included.
  await cli("Codex");
  await expect(model).toHaveValue("");
  await expect(typed).toHaveCount(0);
  await cli("Claude Code");
  await model.selectOption({ label: "Other…" });
  await typed.fill("claude-sample-2");
  await effort.selectOption("max");
  await start("Write the release notes");
  assert.deepEqual(taskRequest(state), {
    cli: "claude",
    model: "claude-sample-2",
    effort: "max",
  });
});

test("New task turns model and effort off for a CLI that has neither", async (t) => {
  const { page, state } = await setup(t, { view: "board" });
  state.copilot = true;
  const { model, effort, cli, start } = await openNewTask(page);
  await effort.selectOption("low");
  await cli("GitHub Copilot");
  for (const select of [model, effort]) {
    await expect(select).toBeDisabled();
    await expect(select).toHaveValue("");
    await expect(select).toHaveAccessibleDescription(
      "Model choices work with Codex, Claude Code and Grok Build. Effort choices work only with Codex and Claude Code.",
    );
  }
  await start("Summarize open issues");
  assert.deepEqual(taskRequest(state), {
    cli: "copilot",
    model: "",
    effort: "",
  });
});

test("New task still takes a typed model when the VM's Codex cannot list its models", async (t) => {
  const { page, state } = await setup(t, { view: "board" });
  state.codexModels = null;
  const { dialog, model, start } = await openNewTask(page);
  await expect
    .poll(() => state.calls.some((c) => c.path === "/codex/models"))
    .toBe(true);
  await expect
    .poll(() => optionLabels(model))
    .toEqual(["CLI default", "Other…"]);
  await model.selectOption({ label: "Other…" });
  await dialog
    .getByRole("textbox", { name: "Model name", exact: true })
    .fill("codex-sample-9");
  await start("Profile the build");
  assert.deepEqual(taskRequest(state), {
    cli: "codex",
    model: "codex-sample-9",
    effort: "",
  });
});

test("the first task form offers the same choices and resets them with the VM's CLI", async (t) => {
  const { page, state } = await setup(t, { empty: true });
  const form = page.locator(".am-inline-task");
  const model = form.getByRole("combobox", { name: "Model", exact: true });
  const effort = form.getByRole("combobox", { name: "Effort", exact: true });
  await model.selectOption("sample-pro");
  await effort.selectOption("medium");
  // Without a VM-wide CLI choice, the VM's CLI changes when Codex signs out
  // and Claude Code stays signed in.
  state.driverAuth = { codex: false, claude: true };
  await expect(model.locator('option[value="opus"]')).toHaveCount(1);
  await expect(model).toHaveValue("");
  await expect(effort).toHaveValue("");
  await model.selectOption("opus");
  await effort.selectOption("low");
  await form
    .getByRole("textbox", { name: "Task", exact: true })
    .fill("Add a health check");
  await form.getByRole("button", { name: "Start task", exact: true }).click();
  await expect(form).toHaveCount(0);
  assert.deepEqual(taskRequest(state), {
    cli: "claude",
    model: "opus",
    effort: "low",
  });
});

test("a disconnected board marks its last observation and recovers without starting work", async (t) => {
  const { page, state } = await setup(t, { view: "board" });
  const card = page
    .getByRole("region", { name: "Task board", exact: true })
    .locator('[data-task-id="builder"]');
  await expect(card).toContainText("Working");
  state.fail = true;
  await expect(page.locator(".am-connection-error")).toBeVisible();
  await expect(card).toContainText("Last known state");
  await expect(page.locator(".am-worker-count")).toContainText(
    "Checking connection",
  );
  state.fail = false;
  await expect(card).toContainText("Working");
  await expect(page.locator(".am-connection-error")).toHaveCount(0);
  assert.equal(state.calls.filter((call) => call.method === "POST").length, 0);
});

test("failed preparation retries keep the operation ID and install only base tools", async (t) => {
  const { page, fixture, state } = await setup(t, {
    empty: true,
    select: false,
    ready: false,
  });
  const id = "a3524395-661c-4bee-aefc-bc733592f15d";
  let posted = [];
  fixture.handlers.set("POST /api/workspace-setups", ({ body, send }) => {
    posted.push(body);
    send(202, {
      ...body,
      vmId: id,
      state: posted.length === 1 ? "failed" : "ready",
      phase: posted.length === 1 ? "image" : "complete",
      error: posted.length === 1 ? "Download unavailable" : null,
      log:
        posted.length === 1
          ? "Ubuntu OCI import failed: manifest unavailable"
          : "",
    });
  });
  const row = vm(10, { id, state: "running", name: "my-workspace" });
  fixture.state.vms.push(row);
  fixture.handlers.set(`GET /api/vms/${id}`, ({ send }) => send(200, row));
  await page
    .getByRole("button", { name: "Create workspace", exact: true })
    .click();
  await expect(page.getByRole("alert")).toContainText("Download unavailable");
  await page.getByText("Installation log", { exact: true }).click();
  await expect(page.locator(".awc-form pre")).toContainText(
    "Ubuntu OCI import failed: manifest unavailable",
  );
  await page
    .getByRole("button", { name: "Continue preparation", exact: true })
    .click();
  await expect
    .poll(
      () =>
        state.calls.filter((c) => c.method === "POST" && c.path === "/prepare")
          .length,
    )
    .toBe(1);
  assert.deepEqual(posted[0], posted[1]);
  assert.deepEqual(state.calls.find((c) => c.path === "/prepare").body, {
    cli: "github",
  });
  state.ready = true;
  state.preparing = false;
  await expect(
    page.getByRole("heading", {
      name: "Connect a repository, then choose your AI",
    }),
  ).toBeVisible({ timeout: 15000 });
  assert.equal(
    state.calls.filter((c) => c.method === "POST" && c.path === "/prepare")
      .length,
    1,
  );
  assert.equal(
    state.calls.filter((c) => c.method === "POST" && c.path === "/tasks")
      .length,
    0,
  );
});

test("a prepared VM with another controller cannot receive automatic CLI installation", async (t) => {
  const { page, fixture, state } = await setup(t, {
    empty: true,
    select: false,
    mismatch: true,
    ready: false,
  });
  const id = "76f11710-583c-42b1-8eaf-ff5a186921ee";
  const row = vm(11, { id, state: "running" });
  fixture.state.vms.push(row);
  fixture.handlers.set(`GET /api/vms/${id}`, ({ send }) => send(200, row));
  fixture.handlers.set("POST /api/workspace-setups", ({ body, send }) =>
    send(202, {
      ...body,
      vmId: id,
      state: "ready",
      phase: "complete",
      error: null,
    }),
  );
  await page
    .getByRole("button", { name: "Create workspace", exact: true })
    .click();
  await expect(page.getByRole("alert")).toContainText("host");
  assert.equal(state.calls.filter((c) => c.method === "POST").length, 0);
  await expect(
    page.getByRole("button", {
      name: "Open the prepared MicroVM",
      exact: true,
    }),
  ).toBeVisible();
});

test(
  "quick start verifies the app, proves its fixed HTTPS address and returns to real AI work",
  { timeout: 45000 },
  async (t) => {
    const { page, state, fixture } = await setup(t);
    const sidebar = page.locator(".am-quick-sidebar");
    await sidebar.getByRole("button", { name: "Run app", exact: true }).click();
    const run = page.getByRole("button", {
      name: "Verify and run",
      exact: true,
    });
    await expect(run).toBeDisabled();
    state.agents.forEach((agent) => (agent.state = "done"));
    await expect(run).toBeEnabled({ timeout: 15000 });
    await run.click();
    const submitted = state.calls.find(
      (c) =>
        c.method === "POST" &&
        c.path.endsWith("/automation") &&
        c.body.action === "run",
    );
    assert.equal(
      submitted.endpoint.includes(`/microvms/${fixture.state.vms[0].id}/`),
      true,
    );
    assert.equal(
      state.calls.some((c) => c.body?.action === "start_preview"),
      false,
    );
    state.automation.run = {
      ...state.automation.run,
      state: "passed",
      phase: "complete",
      appReady: true,
      appRunning: true,
      exitCode: 0,
      log: "Real fixture command completed",
    };
    await page
      .getByRole("button", { name: "Refresh app status", exact: true })
      .click();
    await page
      .getByRole("button", { name: "Connect app address", exact: true })
      .click();
    let proofStatus = 503;
    let savedTarget;
    const publicUrl = "https://workspace-demo.firecrab.dev";
    await page.route("https://workspace-demo.firecrab.dev/**", (route) =>
      route.fulfill({
        contentType: "text/html",
        body: "<!doctype html><title>App preview fixture</title><p>Fixture app</p>",
      }),
    );
    fixture.handlers.set("GET /api/pipe", ({ send }) =>
      send(200, fixture.state.pipe),
    );
    fixture.handlers.set(
      "POST /api/pipe/firecrab-tunnels",
      ({ body, send }) => {
        savedTarget = body.target;
        fixture.state.pipe.firecrabTunnels = [
          {
            subdomain: "workspace-demo",
            publicUrl,
            target: body.target,
            connectorId: "guest-preview",
            connected: true,
            error: null,
          },
        ];
        send(200, fixture.state.pipe);
      },
    );
    fixture.handlers.set(
      "POST /api/pipe/firecrab-tunnels/workspace-demo/check",
      ({ send }) =>
        send(200, {
          url: publicUrl,
          status: proofStatus,
          ok: proofStatus === 200,
          latencyMs: 18,
        }),
    );
    const token = "a".repeat(64);
    await page
      .getByLabel("Firecrab connection token", { exact: true })
      .fill(token);
    await page
      .getByRole("button", { name: "Connect Firecrab address", exact: true })
      .click();
    await expect(page.getByRole("alert")).toContainText("503");
    assert.deepEqual(savedTarget, {
      type: "preview",
      vm_id: fixture.state.vms[0].id,
      url: "https://qa-preview.trycloudflare.com",
    });

    await expect(
      page.getByTitle("Running app preview", { exact: true }),
    ).toHaveCount(0);
    assert.equal(
      (await page.evaluate(() => JSON.stringify(localStorage))).includes(token),
      false,
    );
    proofStatus = 200;
    await page
      .getByRole("button", { name: "Check HTTPS", exact: true })
      .click();
    await expect(page.getByRole("status")).toContainText("HTTPS 200");
    await page
      .getByRole("button", { name: "Open app preview", exact: true })
      .click();
    await expect(
      page.getByTitle("Running app preview", { exact: true }),
    ).toHaveAttribute("src", publicUrl);
    await page.screenshot({
      path: join(tmpdir(), "firecrab-workspace-preview-1440.png"),
    });
    const previous = state.calls.filter(
      (c) => c.path === "/tasks" && c.method === "POST",
    ).length;
    await page
      .getByRole("button", { name: "Ask AI for another change", exact: true })
      .click();
    const dialog = page.getByRole("dialog", { name: "New task", exact: true });
    await expect(dialog).toBeVisible();
    assert.equal(
      state.calls.filter((c) => c.path === "/tasks" && c.method === "POST")
        .length,
      previous,
    );
    await dialog
      .getByRole("textbox", { name: "Task", exact: true })
      .fill("Add a delete button");
    await dialog
      .getByRole("button", { name: "Start task", exact: true })
      .click();
    await expect
      .poll(
        () =>
          state.calls.filter((c) => c.path === "/tasks" && c.method === "POST")
            .length,
      )
      .toBe(previous + 1);
  },
);

test("app run explains a command that is missing in the VM", async (t) => {
  const { page, state } = await setup(t);
  await page
    .locator(".am-quick-sidebar")
    .getByRole("button", { name: "Run app", exact: true })
    .click();
  await expect.poll(() => !!state.automation).toBe(true);
  const refresh = page.getByRole("button", {
    name: "Refresh app status",
    exact: true,
  });
  const result = page.locator(".awa-run");
  const explanation = page.getByText("The command was not found in this VM.", {
    exact: true,
  });
  const failed = (exitCode) => ({
    id: "missing-command",
    state: "failed",
    phase: "tests",
    exitCode,
    appReady: false,
    appRunning: false,
    config: state.automation.config,
    log: "Running project tests\nsh: 1: npm: not found",
  });
  state.automation.run = failed(1);
  await refresh.click();
  await expect(result).toContainText("exit 1");
  await expect(explanation).toHaveCount(0);
  state.automation.run = failed(127);
  await refresh.click();
  await expect(result).toContainText("exit 127");
  await expect(explanation).toBeVisible();
});

async function openSkills(page, locale = "en") {
  await page
    .locator(".am-quick-sidebar")
    .getByRole("button", {
      name: locale === "ko" ? "스킬 스토어" : "Skill store",
      exact: true,
    })
    .click();
}

for (const [width, locale] of [
  [1440, "en"],
  [390, "ko"],
])
  test(`skill store searches skills.sh and installs with the skills CLI at ${width}px in ${locale}`, async (t) => {
    const { page, state } = await setup(t, { width, locale, view: "board" });
    await openSkills(page, locale);
    await expect(page.getByText("skills@1.7.6")).toBeVisible();
    await page
      .getByRole("searchbox", {
        name: locale === "ko" ? "skills.sh 검색" : "Search skills.sh",
      })
      .fill("playwright");
    await page
      .getByRole("button", {
        name: locale === "ko" ? "검색" : "Search",
        exact: true,
      })
      .click();
    await expect(
      page.getByText(locale === "ko" ? "검색 결과 2개" : "2 results"),
    ).toBeVisible();
    // Each result row carries what is needed to compare and install it.
    const row = page.locator(".ask-row", { hasText: "playwright-cli" });
    await expect(row).toContainText("microsoft/playwright-cli");
    await expect(row).toContainText("206,087");
    await row
      .getByRole("button", {
        name:
          locale === "ko" ? "playwright-cli 설치" : "Install playwright-cli",
      })
      .click();
    await expect(page.locator(".ask-installed")).toContainText(
      "playwright-cli",
    );
    await expect(page.locator(".ask-audit")).toContainText("Snyk low");
    const installs = state.calls.filter(
      (c) => c.path === "/skills" && c.method === "POST",
    );
    assert.equal(installs.length, 1);
    assert.deepEqual(installs[0].body, {
      action: "install",
      source: "microsoft/playwright-cli",
      skill: "playwright-cli",
    });
    assert.equal(
      installs[0].headers["x-firecrab-controller-id"],
      "native-controller",
    );
    const search = state.calls.find((c) =>
      c.endpoint.endsWith("/agents/skills/search"),
    );
    assert.ok(search);
    const overflow = await page.evaluate(
      () => document.documentElement.scrollWidth > window.innerWidth,
    );
    assert.equal(overflow, false);
  });

test("installed skills can be removed and updated", async (t) => {
  const { page, state } = await setup(t, { view: "board" });
  state.vmSkills = {
    node: "ready",
    skills: [
      {
        name: "webapp-testing",
        source: "anthropics/skills",
        agents: ["Claude Code", "Codex"],
        status: "tracked",
      },
    ],
  };
  await openSkills(page);
  const installed = page.locator(".ask-installed");
  await expect(installed).toContainText("webapp-testing");
  await expect(installed).toContainText("Claude Code, Codex");
  await installed.getByRole("button", { name: "Update all" }).click();
  await installed
    .getByRole("button", { name: "Remove webapp-testing" })
    .click();
  await expect(installed).not.toContainText("webapp-testing");
  const changes = state.calls
    .filter((c) => c.path === "/skills" && c.method === "POST")
    .map((c) => c.body);
  assert.deepEqual(changes, [
    { action: "update" },
    { action: "remove", skill: "webapp-testing" },
  ]);
});

test("search errors and a missing MicroVM are explained", async (t) => {
  const { page, state } = await setup(t, { view: "board" });
  state.searchError = "skills.sh is unavailable. Try again later.";
  await openSkills(page);
  await expect(page.locator(".ask-installed")).toContainText("Node.js");
  await page.getByRole("searchbox", { name: "Search skills.sh" }).fill("react");
  await page.getByRole("button", { name: "Search", exact: true }).click();
  await expect(page.getByRole("alert")).toContainText(
    "skills.sh is unavailable. Try again later.",
  );
});

test("skills cannot be installed before a MicroVM is selected", async (t) => {
  const { page } = await setup(t, { select: false });
  await openSkills(page);
  await page
    .getByRole("searchbox", { name: "Search skills.sh" })
    .fill("playwright");
  await page.getByRole("button", { name: "Search", exact: true }).click();
  await expect(
    page.getByRole("button", { name: "Install webapp-testing" }),
  ).toBeDisabled();
  await expect(
    page.getByText("Select a MicroVM to install skills"),
  ).toBeVisible();
});

test("the skill store keeps page margins and starts from example searches", async (t) => {
  const { page, state } = await setup(t, { view: "board" });
  await page.setViewportSize({ width: 1440, height: 900 });
  await openSkills(page);
  const store = page.getByRole("region", { name: "Skill store" });
  const margins = await store.evaluate((node) => {
    const box = node.parentElement.getBoundingClientRect();
    const heading = node.querySelector("h2").getBoundingClientRect();
    const search = node.querySelector(".ask-search").getBoundingClientRect();
    return { left: heading.left - box.left, right: box.right - search.right };
  });
  assert.ok(margins.left >= 24 && margins.right >= 24, JSON.stringify(margins));
  await expect(store.locator(".ask-search").locator("input")).toHaveCSS(
    "border-top-width",
    "0px",
  );
  await store.getByRole("button", { name: "playwright", exact: true }).click();
  await expect(
    page.getByRole("searchbox", { name: "Search skills.sh" }),
  ).toHaveValue("playwright");
  await expect(page.getByText("2 results")).toBeVisible();
  assert.ok(
    state.calls.some((c) => c.endpoint.endsWith("/agents/skills/search")),
  );
});

async function openRules(page, locale = "en") {
  await page
    .locator(".am-quick-sidebar")
    .getByRole("button", {
      name: locale === "ko" ? "AGENTS.md 규칙" : "AGENTS.md rules",
      exact: true,
    })
    .click();
}

for (const [width, locale] of [
  [1440, "en"],
  [390, "ko"],
])
  test(`rules default to adding and switch to editing on click at ${width}px in ${locale}`, async (t) => {
    const { page } = await setup(t, { width, locale, view: "board" });
    await openRules(page, locale);
    await expect(
      page.getByText(
        locale === "ko" ? "모든 에이전트에 적용" : "Applies to every agent",
      ),
    ).toBeVisible();
    await expect(
      page.getByText(locale === "ko" ? "새 규칙 추가" : "New rule"),
    ).toBeVisible();
    await page
      .getByRole("button", { name: "- Write English PR titles.", exact: true })
      .click();
    await expect(
      page.getByText(locale === "ko" ? "3번째 규칙 수정 중" : "Editing rule 3"),
    ).toBeVisible();
    await page
      .getByRole("button", {
        name: locale === "ko" ? "수정 취소" : "Cancel edit",
      })
      .click();
    await expect(
      page.getByText(locale === "ko" ? "새 규칙 추가" : "New rule"),
    ).toBeVisible();
    const overflow = await page.evaluate(
      () => document.documentElement.scrollWidth > window.innerWidth,
    );
    assert.equal(overflow, false);
  });

test("a proposal is written only after approval and names its agent", async (t) => {
  const { page, state } = await setup(t, { view: "board" });
  await openRules(page);
  await page.getByRole("combobox", { name: "Agent" }).selectOption("claude");
  await page
    .getByRole("button", { name: "- Write English PR titles.", exact: true })
    .click();
  await page
    .getByRole("textbox", { name: "Rule" })
    .fill("never commit without tests");
  await page.getByRole("button", { name: "Refine", exact: true }).click();
  await expect(page.locator(".arl-del")).toContainText(
    "- Write English PR titles.",
  );
  await expect(page.locator(".arl-ins")).toContainText(
    "- Always run tests before commit.",
  );
  await expect(page.locator(".arl-proposal")).toContainText("Claude Code");
  const refine = state.calls.filter((c) => c.path === "/rules/refine");
  assert.equal(refine.length, 1);
  assert.deepEqual(
    { ...refine[0].body },
    {
      mode: "edit",
      block: 2,
      input: "never commit without tests",
      cli: "claude",
      digest: state.rules.digest,
    },
  );
  assert.equal(state.calls.filter((c) => c.path === "/rules/apply").length, 0);
  await page.getByRole("button", { name: "Approve", exact: true }).click();
  await expect(page.locator(".arl-proposal")).toHaveCount(0);
  const apply = state.calls.filter((c) => c.path === "/rules/apply");
  assert.equal(apply.length, 1);
  assert.equal(apply[0].body.text, "- Always run tests before commit.");
  assert.equal(apply[0].body.mode, "edit");
  assert.equal(apply[0].body.block, 2);
  await expect(
    page.getByRole("button", {
      name: "- Always run tests before commit.",
      exact: true,
    }),
  ).toBeVisible();
});

test("discard and refine again never write", async (t) => {
  const { page, state } = await setup(t, { view: "board" });
  await openRules(page);
  await page.getByRole("textbox", { name: "Rule" }).fill("tests first");
  await page.getByRole("button", { name: "Refine", exact: true }).click();
  await expect(page.locator(".arl-ins")).toContainText(
    "- Always run tests before commit.",
  );
  await page.getByRole("button", { name: "Refine again", exact: true }).click();
  await expect(page.locator(".arl-ins")).toContainText(
    "- Always run every test before each commit.",
  );
  const refine = state.calls.filter((c) => c.path === "/rules/refine");
  assert.equal(
    refine.at(-1).body.previous,
    "- Always run tests before commit.",
  );
  assert.equal(refine.at(-1).body.mode, "add");
  await page.getByRole("button", { name: "Discard", exact: true }).click();
  await expect(page.locator(".arl-proposal")).toHaveCount(0);
  assert.equal(state.calls.filter((c) => c.path === "/rules/apply").length, 0);
});

test("Connect accounts asks for the repository before the coding CLI", async (t) => {
  const { page } = await setup(t, {
    empty: true,
    ready: false,
    authenticated: false,
    project: false,
    selectCli: false,
  });
  await expect(
    page.getByRole("heading", {
      name: "Connect a repository, then choose your AI",
    }),
  ).toBeVisible();
  const repository = await page.locator(".am-vm-repository").boundingBox();
  const cli = await page
    .getByRole("group", { name: "Coding CLI" })
    .boundingBox();
  assert(
    repository.y + repository.height <= cli.y,
    JSON.stringify({ repository, cli }),
  );
  await page
    .locator(".am-quick-sidebar")
    .getByRole("button", { name: "AI tasks", exact: true })
    .click();
  await expect(page.locator(".am-quick-notice")).toContainText(
    "Connect a repository in Connect accounts",
  );
});

test("the Korean Connect accounts heading wraps only between words on a phone", async (t) => {
  const { page } = await setup(t, {
    width: 390,
    locale: "ko",
    empty: true,
    ready: false,
    authenticated: false,
    project: false,
    selectCli: false,
  });
  const heading = page.getByRole("heading", {
    name: "저장소를 연결하고 사용할 AI를 골라 주세요",
  });
  await expect(heading).toBeVisible();
  // The character before each line break; a space means the break fell
  // between words, anything else means a word was split across lines.
  const breaks = await heading.evaluate((h) => {
    const text = h.firstChild;
    const range = document.createRange();
    const tops = [...text.data].map((_, i) => {
      range.setStart(text, i);
      range.setEnd(text, i + 1);
      return range.getBoundingClientRect().top;
    });
    return tops.flatMap((top, i) =>
      i > 0 && top > tops[i - 1] + 1 ? [text.data[i - 1]] : [],
    );
  });
  assert(breaks.length > 0, "the heading fits on one line at 390px");
  assert.deepEqual(
    breaks.filter((c) => c !== " "),
    [],
  );
});

test("the task page names only what is missing and keeps the repository row compact", async (t) => {
  const { page } = await setup(t, {
    authenticated: false,
    github: {
      state: "failed",
      error:
        "GitHub authorization ended or expired. Start again to get a new code.",
    },
  });
  const nav = (name) =>
    page
      .locator(".am-quick-sidebar")
      .getByRole("button", { name, exact: true })
      .click();
  const githubAuth = page.getByRole("button", {
    name: "Connect with GitHub AUTH",
  });
  await nav("AI tasks");
  const notice = page.locator(".am-quick-notice");
  await expect(notice).toContainText("Sign in to Codex");
  await expect(notice).not.toContainText("repository");
  await expect(
    page.getByText("example/project", { exact: true }),
  ).toBeVisible();
  await expect(githubAuth).toHaveCount(0);
  await nav("Connect accounts");
  await expect(githubAuth).toBeVisible();
});

test("the account step shows each coding CLI's connection state without a dead start button", async (t) => {
  const { page, state } = await setup(t, { empty: true });
  state.driverAuth = { codex: false, claude: true };
  await page
    .locator(".am-quick-sidebar")
    .getByRole("button", { name: "Connect accounts", exact: true })
    .click();
  const choice = (name) =>
    page
      .getByRole("group", { name: "Coding CLI" })
      .locator("label", { has: page.getByRole("checkbox", { name }) });
  await expect(choice("Codex")).toContainText("Not signed in");
  await expect(choice("Claude Code")).toContainText("Connected");
  await expect(
    page.getByRole("button", { name: "Start an AI task", exact: true }),
  ).toHaveCount(0);
  state.ready = false;
  await page.reload();
  await page
    .locator(".am-quick-sidebar")
    .getByRole("button", { name: "Connect accounts", exact: true })
    .click();
  await expect(choice("Codex")).toContainText("Not installed");
  await expect(choice("Claude Code")).toContainText("Not installed");
});

test("checked coding CLIs install one after another and each signs in on its own", async (t) => {
  const { page, state } = await setup(t, {
    empty: true,
    ready: false,
    authenticated: false,
    selectCli: false,
  });
  state.driverReady = { codex: false, claude: false };
  const group = page.getByRole("group", { name: "Coding CLI" });
  const box = (name) => page.getByRole("checkbox", { name, exact: true });
  const row = (name) => group.getByRole("listitem").filter({ has: box(name) });
  const prepared = () =>
    state.calls
      .filter((c) => c.method === "POST" && c.path === "/prepare")
      .map((c) => c.body.cli);
  const install = page.getByRole("button", {
    name: "Install selected CLIs",
    exact: true,
  });
  await expect(install).toBeDisabled();
  await box("Codex").check();
  await box("Claude Code").check();
  await install.click();
  // The VM installs one CLI at a time; the next one waits its turn.
  await expect.poll(prepared).toEqual(["codex"]);
  await expect(row("Claude Code")).toContainText("Waiting");
  await expect(row("Codex")).toContainText(/Installing… [1-9]\d*s/);
  await page.screenshot({
    path: join(tmpdir(), "firecrab-cli-install-queue-1440.png"),
  });
  state.preparing = false;
  state.preparation = {
    state: "failed",
    cli: "codex",
    error: "Codex download failed",
  };
  await expect.poll(prepared, { timeout: 10000 }).toEqual(["codex", "claude"]);
  await expect(row("Claude Code")).toContainText("Installing…");
  state.preparing = false;
  state.preparation = { state: "ready", cli: "claude", error: null };
  state.ready = true;
  state.driverReady.claude = true;
  await expect(row("Claude Code")).toContainText("Not signed in", {
    timeout: 10000,
  });
  await expect(row("Codex")).toContainText("Install failed");
  await expect(box("Codex")).not.toBeChecked();
  await expect(box("Claude Code")).toBeChecked();
  await expect(box("Claude Code")).toBeDisabled();
  // A failed CLI can be checked and installed again.
  await box("Codex").check();
  await install.click();
  await expect.poll(prepared).toEqual(["codex", "claude", "codex"]);
  state.preparing = false;
  state.preparation = { state: "ready", cli: "codex", error: null };
  state.driverReady.codex = true;
  await expect(
    page.getByRole("button", { name: "Connect Codex account", exact: true }),
  ).toBeVisible({ timeout: 10000 });
  await page.screenshot({
    path: join(tmpdir(), "firecrab-cli-install-signin-1440.png"),
  });
  await page
    .getByRole("button", { name: "Connect Claude Code account", exact: true })
    .click();
  assert.deepEqual(
    state.calls.filter((c) => c.path === "/login").map((c) => c.body.cli),
    ["claude"],
  );
  assert.equal(
    state.calls.filter((c) => c.method === "POST" && c.path === "/tasks")
      .length,
    0,
  );
});

test("agent picker lists only logged-in Codex and Claude Code", async (t) => {
  const { page, state } = await setup(t, { view: "board" });
  state.driverAuth = { codex: true, claude: false };
  await openRules(page);
  const picker = page.getByRole("combobox", { name: "Agent" });
  await expect(picker.locator("option")).toHaveText(["Codex"]);
  state.driverAuth = { codex: false, claude: false };
  await page.reload();
  await openRules(page);
  await expect(page.getByRole("textbox", { name: "Rule" })).toHaveCount(0);
  await expect(
    page.locator(".arl").getByRole("button", { name: "Connect accounts" }),
  ).toBeVisible();
});

test("rules are read-only until the repository is ready", async (t) => {
  const { page, state } = await setup(t, { view: "board" });
  state.rules = {
    state: "unavailable",
    reason: "Prepare the repository in Workspace first.",
    exists: false,
    text: "",
    digest: "",
    blocks: [],
  };
  await openRules(page);
  await expect(
    page.getByText("Prepare the repository in Workspace first."),
  ).toBeVisible();
  await expect(page.getByRole("textbox", { name: "Rule" })).toHaveCount(0);
  await page.locator(".arl").getByRole("button", { name: "Workspace" }).click();
  await expect(
    page.locator(".am-quick-sidebar [aria-current=step]"),
  ).toContainText("Workspace");
});

test("a refine failure leaves the file unchanged", async (t) => {
  const { page, state } = await setup(t, { view: "board" });
  state.refineError =
    "The MicroVM command timed out. Check its terminal before retrying.";
  await openRules(page);
  await page.getByRole("textbox", { name: "Rule" }).fill("keep this text");
  await page.getByRole("button", { name: "Refine", exact: true }).click();
  await expect(page.getByRole("alert")).toContainText(
    "The MicroVM command timed out. Check its terminal before retrying.",
  );
  await expect(page.getByRole("textbox", { name: "Rule" })).toHaveValue(
    "keep this text",
  );
  assert.equal(state.calls.filter((c) => c.path === "/rules/apply").length, 0);
});

test("a changed file asks for reload", async (t) => {
  const { page, state } = await setup(t, { locale: "ko", view: "board" });
  state.applyError = "The file changed. Reload it and refine again.";
  await openRules(page, "ko");
  await page.getByRole("textbox", { name: "규칙" }).fill("x");
  await page.getByRole("button", { name: "다듬기", exact: true }).click();
  await page.getByRole("button", { name: "승인", exact: true }).click();
  await expect(page.getByRole("alert")).toContainText(
    "파일이 바뀌었습니다. 다시 불러온 뒤 다시 다듬어 주세요.",
  );
});

for (const [width, height] of [
  [1440, 760],
  [390, 760],
])
  test(`AI Sandbox pages never scroll the window below the app at ${width}px`, async (t) => {
    const { page, state } = await setup(t, { width, view: "board" });
    await page.setViewportSize({ width, height });
    state.search = {
      query: "skill",
      count: 40,
      skills: Array.from({ length: 40 }, (_, i) => ({
        name: `skill-${i}`,
        skill: `skill-${i}`,
        source: "owner/repo",
        installs: i,
      })),
    };
    // When the window can scroll, name the elements that reach below it. An
    // absolutely positioned element escapes scroll boxes that are not positioned.
    const overflow = () =>
      page.evaluate(() => {
        const gap = document.scrollingElement.scrollHeight - window.innerHeight;
        if (gap <= 0) return null;
        const below = [...document.querySelectorAll("body *")]
          .filter((e) => e.getBoundingClientRect().bottom > window.innerHeight)
          .filter((e) => getComputedStyle(e).position === "absolute")
          .slice(0, 4)
          .map(
            (e) => `${e.tagName.toLowerCase()}.${[...e.classList].join(".")}`,
          );
        return { gap, below };
      });
    const sidebar = page.locator(".am-quick-sidebar");
    for (const name of [
      "Workspace",
      "Connect accounts",
      "AI tasks",
      "AGENTS.md rules",
      "Skill store",
      "Settings",
    ]) {
      await sidebar.getByRole("button", { name, exact: true }).click();
      if (name === "Skill store") {
        await page
          .getByRole("searchbox", { name: "Search skills.sh" })
          .fill("skill");
        await page.getByRole("button", { name: "Search", exact: true }).click();
        await expect(page.getByText("40 results")).toBeVisible();
      }
      await page.waitForTimeout(300);
      assert.equal(JSON.stringify(await overflow()), "null", name);
    }
  });

for (const [width, height] of [
  [1440, 900],
  [1100, 740],
])
  test(`terminal text keeps its padding on every side at ${width}px`, async (t) => {
    const { page } = await setup(t);
    await page.setViewportSize({ width, height });
    const session = await openTerminals(page);
    await page.waitForTimeout(600);
    // xterm's fit addon measures the parent's border box and subtracts only
    // the .xterm element's own padding. Padding on the parent is not removed,
    // so the text grid grows past it and the right and bottom edges are cut.
    const gaps = await session
      .first()
      .locator(".am-terminal")
      .evaluate((box) => {
        const outer = box.getBoundingClientRect();
        const text = box.querySelector(".xterm-screen").getBoundingClientRect();
        return {
          left: text.left - outer.left,
          top: text.top - outer.top,
          right: outer.right - text.right,
          bottom: outer.bottom - text.bottom,
        };
      });
    const message = JSON.stringify(gaps);
    assert.ok(gaps.left >= 12, message);
    assert.ok(gaps.top >= 12, message);
    assert.ok(gaps.right >= gaps.left - 1, message);
    assert.ok(gaps.bottom >= gaps.top - 1, message);
  });

test("terminal refits when a loaded font changes its cell dimensions", async (t) => {
  const { page, state } = await setup(t);
  const session = await openTerminals(page);
  await page.waitForTimeout(600);
  await page.evaluate(async () => {
    for (const font of [...document.fonts])
      if (font.family === "JetBrains Mono") document.fonts.delete(font);
    const font = new FontFace(
      "JetBrains Mono",
      'local("Arial"), local("Liberation Sans"), local("DejaVu Sans")',
      { sizeAdjust: "140%", ascentOverride: "150%", descentOverride: "20%" },
    );
    await font.load();
    document.fonts.add(font);
  });
  // The next fit can measure the new font after it has chosen rows and columns.
  const before = resizes(state);
  // Cross at least one terminal cell boundary when the viewport changes.
  await page.setViewportSize({ width: 1312, height: 836 });
  await expect.poll(() => resizes(state)).toBeGreaterThan(before);
  await expect
    .poll(() =>
      session
        .first()
        .locator(".am-terminal")
        .evaluate((box) => {
          const outer = box.getBoundingClientRect();
          const text = box
            .querySelector(".xterm-screen")
            .getBoundingClientRect();
          return (
            text.left - outer.left >= 12 &&
            text.top - outer.top >= 12 &&
            outer.right - text.right >= text.left - outer.left - 1 &&
            outer.bottom - text.bottom >= text.top - outer.top - 1
          );
        }),
    )
    .toBe(true);
  const sent = resizes(state);
  await page.waitForTimeout(600);
  assert.equal(resizes(state), sent, "font changes kept resizing the terminal");
});
