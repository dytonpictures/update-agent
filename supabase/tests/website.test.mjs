import { test } from "node:test";
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { copyFileSync, mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

test("Website trennt Lokalauswertung, öffentliche Konfiguration und vertrauliche Schlüssel", () => {
  const cwd = mkdtempSync(join(tmpdir(), "ua-intern-"));
  try {
    for (const datei of ["server.mjs", "app.js", "import.js", "index.html", "stil.css"]) {
      copyFileSync(new URL("../../intern/" + datei, import.meta.url), join(cwd, datei));
    }
    const build = (env) => spawnSync(process.execPath, ["server.mjs", "build"], { cwd, env }).status;
    const lesen = () => readFileSync(join(cwd, "dist/config.js"), "utf8");
    const projekt = { SUPABASE_PROJECT_REF: "abcdefghijklmnopqrst" };
    const html = spawnSync(process.execPath, ["server.mjs", "offline"], {
      cwd, env: projekt, encoding: "utf8",
    });
    assert.equal(html.status, 0);
    assert.match(html.stdout, /connect-src 'none'/);
    assert.match(html.stdout, /"offline":true/);
    assert.doesNotMatch(html.stdout, /<script src=|rel="stylesheet"|abcdefghijklmnopqrst/);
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
    assert.doesNotMatch(lesen(), /geheim|offline/);
    assert.equal(build({ ...projekt, OFFLINE: "1" }), 0);
    assert.match(lesen(), /offline/);
    assert.doesNotMatch(lesen(), /projekt|key/);
  } finally {
    rmSync(cwd, { recursive: true, force: true });
  }
});

import { runInNewContext } from "node:vm";
const parser = {};
runInNewContext(readFileSync(new URL("../../intern/import.js", import.meta.url), "utf8"), parser);
test("Lokale Auswertung zählt nur echte Fehler und erfindet keine Kennungen", () => {
  const zeit = Date.parse("2027-01-01T10:00:00Z");
  const protokoll = [
    "[2026-12-31 16:02:32 UTC] Alles aktuell.",
    "[2026-12-31 16:02:33 UTC] Agent-Update konnte nicht geprüft werden: Download fehlgeschlagen: curl: (22) The requested URL returned error: 404",
    "[2026-12-31 16:02:34 UTC] Fertig: 2 erfolgreich, 0 fehlgeschlagen.",
    "[2026-11-30 12:00:00 UTC] FEHLER: winget 0x80070005",
  ].join("\n");
  assert.equal(parser.lokalLesen([], zeit).gruppen.length, 0);
  const daten = parser.lokalLesen(parser.einlesen(protokoll, zeit), zeit);
  assert.equal(daten.kennungen, 0);
  assert.equal(daten.gruppen.length, 1);
  assert.equal(daten.gruppen[0].gruppe, "agent:HTTP 404");
  assert.equal(daten.gruppen[0].anzahl, 1);
  assert.equal(daten.tage["2026-12-31"], 1);
});
test("JSON-Export und kopierter Bericht bleiben getrennt von GitHub", () => {
  const json = JSON.stringify([{
    zeit: "10:33",
    meldung: "Fehler 0x80070005",
    quelle: "winget",
    stufe: "Fehler",
  }, { stufe: "Info", quelle: "Office", meldung: "OK" }]);
  const id = "ua-" + "c".repeat(32);
  const text = "**Erkannter Fehler:** winget 0x80070005\n| Kennung | " + id + " |";
  const daten = parser.lokalLesen([...parser.einlesen(json), ...parser.einlesen(text)]);
  assert.equal(daten.kennungen, 1);
  assert.equal(daten.gruppen[0].anzahl, 2);
  assert.equal(daten.gruppen[0].issue, undefined);
  assert.ok(daten.gruppen[0].zeilen.every((e) => !e.bericht.includes(id)));
});
