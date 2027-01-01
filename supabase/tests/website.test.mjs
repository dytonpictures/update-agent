import { test } from "node:test";
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { copyFileSync, mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

test("Website trennt Demo, öffentliche Konfiguration und vertrauliche Schlüssel", () => {
  const cwd = mkdtempSync(join(tmpdir(), "ua-intern-"));
  try {
    for (const datei of ["server.mjs", "app.js", "index.html", "stil.css"]) {
      copyFileSync(new URL("../../intern/" + datei, import.meta.url), join(cwd, datei));
    }
    const build = (env) => spawnSync(process.execPath, ["server.mjs", "build"], { cwd, env }).status;
    const lesen = () => readFileSync(join(cwd, "dist/config.js"), "utf8");
    const projekt = { SUPABASE_PROJECT_REF: "abcdefghijklmnopqrst" };
    assert.notEqual(build({}), 0);
    assert.notEqual(build({ ...projekt, SUPABASE_PUBLISHABLE_KEY: "sb_secret_" + "a".repeat(32) }), 0);
    assert.equal(
      build({
        ...projekt,
        SUPABASE_PUBLISHABLE_KEY: "sb_publishable_" + "b".repeat(32),
        REPORT_WORKER_TOKEN: "geheim",
      }),
      0,
    );
    assert.match(lesen(), /sb_publishable_/);
    assert.doesNotMatch(lesen(), /geheim|demo/);
    assert.equal(build({ ...projekt, DEMO: "1" }), 0);
    assert.match(lesen(), /demo/);
    assert.doesNotMatch(lesen(), /projekt|key/);
  } finally {
    rmSync(cwd, { recursive: true, force: true });
  }
});
