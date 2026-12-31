// Nur den aktuellen Fehler auswerten. Im Log können ältere, fremde Fehler stehen.
export function gruppe(text) {
  const kopf = text.split("**Letzte Log-Zeilen**")[0];
  const ursache = kopf.match(/^\*\*Erkannter Fehler:\*\* (.+)$/m)?.[1];
  const fehler = kopf.split("**Fehlgeschlagene Updates**")[1]?.trim().split("\n") ?? [];
  const gruppen = new Set();
  for (const zeile of [ursache, ...fehler]) {
    if (!zeile) continue;
    const quellen = new Set(
      [...zeile.toLowerCase().matchAll(/\b(winget|choco(?:latey)?|windows[ -]updates?|office|update-agent)\b/g)]
        .map(([q]) =>
          q.startsWith("windows") ? "windows" : q === "chocolatey" ? "choco" : q === "update-agent" ? "agent" : q
        ),
    );
    for (const [code] of zeile.matchAll(/\b0x[89a-f][a-f0-9]{7}\b/gi)) {
      if (quellen.size !== 1) return null;
      gruppen.add([...quellen][0] + ":0x" + code.slice(2).toUpperCase());
    }
  }
  if (gruppen.size > 0) return gruppen.size === 1 ? [...gruppen][0] : null;
  if (
    ursache?.includes("Bitte config.json prüfen. Die gespeicherten Einstellungen konnten nicht geladen werden.")
  ) {
    return "agent:konfiguration";
  }
  // Ohne Fehlercode nur eindeutig erkennbare, feste Kategorien verwenden.
  for (const zeile of [ursache, ...fehler]) {
    const quelle = zeile?.match(/, (winget|choco|office)\): /)?.[1];
    if (!quelle) continue;
    if (/zeitlimit|timed out|timeout/i.test(zeile)) gruppen.add(quelle + ":zeitlimit");
    if (/zugriff verweigert|access denied/i.test(zeile)) gruppen.add(quelle + ":zugriff");
  }
  return gruppen.size === 1 ? [...gruppen][0] : null;
}

const bytes = new TextEncoder();
async function hash(text) {
  const wert = await crypto.subtle.digest("SHA-256", bytes.encode(text));
  return Array.from(new Uint8Array(wert), (b) => b.toString(16).padStart(2, "0")).join("");
}

export function dienst(env, abruf) {
  async function rpc(name, daten) {
    const key = env("SUPABASE_SERVICE_ROLE_KEY");
    if (!key) throw Error();
    const res = await abruf(env("SUPABASE_URL") + "/rest/v1/rpc/ua_" + name, {
      method: "POST",
      redirect: "error",
      signal: AbortSignal.timeout(10000),
      headers: { apikey: key, Authorization: "Bearer " + key, "Content-Type": "application/json" },
      body: JSON.stringify(daten),
    });
    if (!res.ok) throw Error();
    return res.json();
  }

  return async (req) => {
    const status = (n) => new Response(null, { status: n });
    if (req.method !== "POST") return status(405);
    const pfad = new URL(req.url).pathname.split("/").pop();
    try {
      if (pfad === "abholen" || pfad === "zuordnen") {
        const token = env("REPORT_WORKER_TOKEN");
        if (!token || token.length < 32 || req.headers.get("x-worker-token") !== token) return status(403);
        if (pfad === "abholen") return Response.json(await rpc(pfad, {}));
        const { ticket, issue } = await req.json();
        if (
          !Number.isSafeInteger(issue) || issue < 1 || typeof ticket !== "string" ||
          !/^[0-9a-f]{8}(-[0-9a-f]{4}){3}-[0-9a-f]{12}$/.test(ticket)
        ) return status(400);
        return status(await rpc(pfad, { p_ticket: ticket, p_issue: issue }) === true ? 204 : 409);
      }
      if (pfad !== "reports") return status(404);
      if (req.headers.get("content-type") !== "text/plain; charset=utf-8") return status(415);
      const n = Number(req.headers.get("content-length"));
      if (!Number.isInteger(n) || n < 0 || n > 32768 || !req.body) return status(413);
      const buffer = new Uint8Array(n || 32768);
      let offset = 0;
      for await (const teil of req.body) {
        if (offset + teil.length > buffer.length) return status(413);
        buffer.set(teil, offset);
        offset += teil.length;
      }
      const text = new TextDecoder().decode(buffer.subarray(0, offset));
      if ((n && offset !== n) || !text.trim() || text.includes("\0")) return status(400);
      const id = text.match(/^\| Kennung \| (ua-[0-9a-f]{32}) \|\r?$/m)?.[1];
      if (!id) return status(422);
      const ok = await rpc("eingang", {
        p_beleg: await hash(text),
        p_kennung: await hash(id),
        p_gruppe: gruppe(text),
        p_bericht: text.replaceAll(id, "<Kennung>"),
      });
      return status(ok === true ? 204 : 429);
    } catch {
      // Weder Inhalt noch Schlüssel in Fehlermeldungen oder Logs übernehmen.
      return status(503);
    }
  };
}
