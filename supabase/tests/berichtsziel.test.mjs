import test from "node:test";
import assert from "node:assert/strict";
import { generateKeyPairSync, verify } from "node:crypto";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { spawnSync } from "node:child_process";
import { fileURLToPath } from "node:url";

for (const tag of ["v0.5.1", "v0.5.1-early"]) {
  test(`Freigabe für ${tag} ist an Projekt und Kanal gebunden und nicht überschreibbar`, () => {
    const cwd = mkdtempSync(join(tmpdir(), "ua-freigabe-"));
    try {
      const { publicKey, privateKey } = generateKeyPairSync("ed25519");
      const projekt = "abcdefghijklmnopqrst";
      const skript = fileURLToPath(new URL("../../.github/scripts/berichtsziel.mjs", import.meta.url));
      const ausfuehren = (ref, version = tag) =>
        spawnSync(process.execPath, [skript], {
          cwd,
          env: {
            GITHUB_REF_NAME: version,
            REPORT_PROJECT_REF: ref,
            UPDATE_SIGNING_KEY: privateKey.export({ format: "der", type: "pkcs8" }).subarray(-32).toString("base64"),
          },
        }).status;
      const pub = publicKey.export({ format: "der", type: "spki" }).subarray(-32);
      writeFileSync(join(cwd, "update-signing-key.pub"), pub.toString("base64"));
      assert.notEqual(ausfuehren("https://fremd.invalid/"), 0);
      for (const falsch of ["", "main", "v0.5.1-beta", "v0.5.1/early"]) {
        assert.notEqual(ausfuehren(projekt, falsch), 0);
      }
      assert.equal(ausfuehren(projekt), 0);
      const ziel = JSON.parse(readFileSync(join(cwd, "berichte.json"), "utf8"));
      assert.equal(ziel.projekt, projekt);
      const sig = Buffer.from(ziel.signatur, "base64");
      for (const zielTag of ["v0.5.0", "v0.5.1", "v0.5.1-early"]) {
        const daten = Buffer.from(`update-agent/reports/${zielTag}/${projekt}`);
        assert.equal(verify(null, daten, publicKey, sig), zielTag === tag);
      }
      assert.notEqual(ausfuehren(projekt), 0);
    } finally {
      rmSync(cwd, { recursive: true });
    }
  });
}
