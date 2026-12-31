import { openDatabase } from "./demo/engine.mjs";
import { readFileSync } from "node:fs";
import assert from "node:assert/strict";
const run = await openDatabase(readFileSync("demo/pagesprout.wasm"));
run("BEGIN");
for (let i = 1; i <= 24; i++) run("PUT " + i + " value");
assert.equal(run("COMMIT").pages.length, 1);
run("BEGIN");
assert.equal(run("PUT 25 café").pages.length, 3);
assert.deepEqual(JSON.parse(run("SCAN 24 25").result), [
  [24, "value"],
  [25, "café"],
]);
assert.equal(run("ROLLBACK").pages.length, 1);
assert.equal(run("GET 25").result, "[]");
assert.ok(run("oops").error);
