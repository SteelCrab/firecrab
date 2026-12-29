import { test } from "node:test";
import assert from "node:assert/strict";
import { isValidRam, stepRamValue } from "../src/model.ts";

test("memory accepts 128 MiB steps including non-powers of two", () => {
  for (const mib of [128, 512, 768, 3072, 32768]) assert.ok(isValidRam(mib));
  for (const mib of [0, 127, 129, 768.5, 32896, NaN]) assert.ok(!isValidRam(mib));
  assert.equal(stepRamValue(640, 1), 768);
  assert.equal(stepRamValue(770, -1), 768);
  assert.equal(stepRamValue(128, -1), 128);
  assert.equal(stepRamValue(32768, 1), 32768);
});
