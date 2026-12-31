import test from "node:test";
import assert from "node:assert/strict";
import { dienst, gruppe } from "../functions/reports/dienst.mjs";
import { abgleichen } from "../../.github/scripts/berichte.mjs";

const id = "ua-" + "a".repeat(32);
const text = "| Kennung | " + id +
  " |\n**Fehlgeschlagene Updates**\n- Firefox (Mozilla.Firefox, winget): 0x8a150001\n**Letzte Log-Zeilen**\nWindows Update 0x80070005";
const env = {
  REPORT_PROJECT_REF: "a".repeat(20),
  REPORT_WORKER_TOKEN: "b".repeat(64),
  GITHUB_TOKEN: "github",
  SUPABASE_SERVICE_ROLE_KEY: "server",
  SUPABASE_URL: "https://test.invalid",
};
const anfrage = (body, pfad = "reports") =>
  new Request("https://test.invalid/" + pfad, {
    method: "POST",
    headers: { "Content-Type": "text/plain; charset=utf-8" },
    body,
  });

test("Erkennt Quelle und Fehler, ignoriert ältere Logzeilen und mehrdeutige Berichte", () => {
  assert.equal(gruppe(text), "winget:0x8A150001");
  assert.equal(
    gruppe("**Erkannter Fehler:** Fehler bei der Suche nach Windows-Updates: 0x80070005"),
    "windows:0x80070005",
  );
  assert.equal(gruppe(text.replace("0x8a150001", "Zeitlimit erreicht")), "winget:zeitlimit");
  assert.equal(gruppe(text.replace("0x8a150001", "0x80070005 0x80070006")), null);
  assert.equal(gruppe("Unbekannt"), null);
});

test("Kein öffentlicher Lesezugriff, kein Durchreichen der Kennung, nur erlaubte Felder", async () => {
  let aufrufe = 0;
  const handler = dienst((k) => env[k], async (url, opts) => {
    aufrufe++;
    assert.equal(url, "https://test.invalid/rest/v1/rpc/ua_eingang");
    assert.ok(!opts.body.includes(id));
    const daten = JSON.parse(opts.body);
    assert.equal(daten.p_gruppe, "winget:0x8A150001");
    assert.equal(daten.p_kennung.length, 64);
    assert.equal(daten.p_bericht, text.replace(id, "<Kennung>"));
    return Response.json(true);
  });
  assert.equal((await handler(anfrage("x", "abholen"))).status, 403);
  assert.equal((await handler(anfrage("x", "zuordnen"))).status, 403);
  assert.equal((await handler(anfrage("x"))).status, 422);
  assert.equal((await handler(anfrage("x".repeat(32769)))).status, 413);
  assert.equal((await handler(anfrage(text))).status, 204);
  assert.equal(aufrufe, 1);
});

test("Verlorene Bestätigung erzeugt auch bei geschlossenem Issue kein Duplikat", async () => {
  const issues = [];
  let versuche = 0;
  const abruf = async (url, opts) => {
    if (url.includes(".supabase.co/")) {
      assert.equal(opts.headers["x-worker-token"], env.REPORT_WORKER_TOKEN);
      assert.equal(opts.headers.Authorization, undefined);
      if (url.endsWith("abholen")) {
        return Response.json({
          gruppe: "winget:0x80070005",
          kennungen: 3,
          meldungen: 5,
          ticket: "privat",
          bericht: "GEHEIMER-BERICHT",
        });
      }
      assert.equal(JSON.parse(opts.body).issue, 17);
      return new Response(null, { status: ++versuche === 1 ? 503 : 204 });
    }
    assert.equal(opts.headers.Authorization, "Bearer github");
    assert.equal(opts.headers["x-worker-token"], undefined);
    if (opts.method === "GET") return Response.json(issues);
    assert.ok(!opts.body.includes("GEHEIMER-BERICHT"));
    issues.push({ ...JSON.parse(opts.body), user: { login: "github-actions[bot]" }, number: 17, state: "closed" });
    return Response.json({ number: 17 });
  };
  await assert.rejects(abgleichen(env, abruf), /503/);
  await abgleichen(env, abruf);
  assert.equal(issues.length, 1);
  assert.equal(versuche, 2);
});

test("Unzulässige Gruppendaten gelangen nie zu GitHub", async () => {
  for (const gruppe of ["winget:0x80070005\n@name", "Text", "__proto__:zeitlimit"]) {
    let aufrufe = 0;
    await assert.rejects(
      abgleichen(env, async () => {
        aufrufe++;
        return Response.json({ gruppe, kennungen: 3, meldungen: 3 });
      }),
      /Ungültige Gruppe/,
    );
    assert.equal(aufrufe, 1);
  }
});

test("Edge Function und Worker tauschen ausschließlich Zähler und Ticket aus", async () => {
  let gespeichert;
  const ticket = "01345678-0000-0000-0000-000000000001";
  const handler = dienst((k) => env[k], async (url, opts) => {
    if (url.endsWith("ua_abholen")) {
      return Response.json({ gruppe: "agent:konfiguration", meldungen: 4, kennungen: 3, ticket });
    }
    if (url.endsWith("ua_zuordnen")) {
      gespeichert = JSON.parse(opts.body);
      return Response.json(true);
    }
    throw Error();
  });
  await abgleichen(env, async (url, opts) => {
    if (url.includes(".supabase.co/")) return handler(new Request(url, opts));
    return Response.json(opts.method === "GET" ? [] : { number: 91 });
  });
  assert.deepEqual(gespeichert, { p_ticket: ticket, p_issue: 91 });
});
