import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { chromium } from "playwright-core";
import { expect } from "@playwright/test";
import { createFixtureServer } from "./fixture-server.mjs";

test("a retired service tunnel stays visible with only Delete available", async (t) => {
  const fixture = await createFixtureServer(
    fileURLToPath(new URL("../dist", import.meta.url)),
    0,
  );
  t.after(() => fixture.close());
  const browser = await chromium.launch({ headless: true });
  t.after(() => browser.close());
  const page = await browser.newPage();
  fixture.state.pipe.quickTunnels = [
    {
      id: "11111111-1111-4111-8111-111111111111",
      name: "Firecrab: shop",
      target: {
        type: "service",
        service_id: "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa",
      },
      unit: { loadState: "loaded", activeState: "active", subState: "running" },
      publicUrl: null,
    },
  ];
  await page.goto(fixture.url + "/#/pipe/quick-tunnel");
  const row = page.getByRole("row").filter({ hasText: "Firecrab: shop" });
  await expect(row).toContainText("Retired service");
  await row.getByRole("button", { name: "Firecrab: shop actions" }).click();
  await expect(page.getByText("Delete", { exact: true })).toBeVisible();
  for (const name of ["Edit", "Start", "Stop", "Restart"]) {
    await expect(page.getByText(name, { exact: true })).toHaveCount(0);
  }
});
