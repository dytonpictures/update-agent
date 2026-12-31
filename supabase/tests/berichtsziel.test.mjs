import test from "node:test";
import assert from "node:assert/strict";
import { generateKeyPairSync, verify } from "node:crypto";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { spawnSync } from "node:child_process";
import { fileURLToPath } from "node:url";

test("Freigabe ist an Projekt und Version gebunden und nicht überschreibbar", () => {
  const cwd = mkdtempSync(join(tmpdir(), "ua-freigabe-"));
  try {
    const { publicKey, privateKey } = generateKeyPairSync("ed25519");
    const projekt = "abcdefghijklmnopqrst";
    const skript = fileURLToPath(new URL("../../.github/scripts/berichtsziel.mjs", import.meta.url));
    const ausfuehren = (ref) =>
      spawnSync(process.execPath, [skript], {
        cwd,
        env: {
          REPORT_PROJECT_REF: ref,
          UPDATE_SIGNING_KEY: privateKey.export({ format: "der", type: "pkcs8" }).subarray(-32).toString("base64"),
        },
      }).status;
    const pub = publicKey.export({ format: "der", type: "spki" }).subarray(-32);
    writeFileSync(join(cwd, "update-signing-key.pub"), pub.toString("base64"));
    assert.notEqual(ausfuehren("https://fremd.invalid/"), 0);
    assert.equal(ausfuehren(projekt), 0);
    const ziel = JSON.parse(readFileSync(join(cwd, "berichte.json"), "utf8"));
    assert.equal(ziel.projekt, projekt);
    const sig = Buffer.from(ziel.signatur, "base64");
    assert.ok(verify(null, Buffer.from("update-agent/reports/v0.5.0/" + projekt), publicKey, sig));
    assert.ok(!verify(null, Buffer.from("update-agent/reports/v0.5.1/" + projekt), publicKey, sig));
    assert.notEqual(ausfuehren(projekt), 0);
  } finally {
    rmSync(cwd, { recursive: true });
  }
});
