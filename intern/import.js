"use strict";
// Ausschließlich im lokalen Modus. Kein Netz, keine Speicherung außerhalb dieser Seite.
function einlesen(inhalt, jetzt = Date.now()) {
  const text = inhalt.replace(/^\uFEFF/, "").replaceAll("\r", "").trim();
  const eintraege = [];
  function aufnehmen(zeit, meldung, quelle, kennung = null, bericht = meldung) {
    if (typeof meldung !== "string" || !meldung.trim()) return;
    const zeittext = typeof zeit === "string" ? zeit : "";
    const stempel = /^\d{4}-\d\d-\d\d \d\d:\d\d:\d\d( UTC)?$/.test(zeittext)
      ? Date.parse(zeittext.slice(0, 19).replace(" ", "T") + (zeittext.endsWith(" UTC") ? "Z" : ""))
      : NaN;
    const eingang = Number.isFinite(stempel) ? stempel : jetzt;
    const quelleWort = (quelle || meldung).toLowerCase();
    const ursprung = /windows[ -]updates?|winupd /.test(quelleWort)
      ? "windows"
      : /chocolatey|choco/.test(quelleWort)
      ? "choco"
      : quelleWort.match(/\b(winget|office|apt|snap|flatpak)\b/)?.[1] || "agent";
    const hex = meldung.match(/\b0x([89a-f][0-9a-f]{7})\b/i);
    const http = meldung.match(/(?:http(?: status)?|returned error|http-fehler)[: ]+(\d{3})\b/i);
    const code = hex
      ? "0x" + hex[1].toUpperCase()
      : http
      ? "HTTP " + http[1]
      : /config\.json/i.test(meldung)
      ? "konfiguration"
      : /zeitlimit|timed out|timeout/i.test(meldung)
      ? "zeitlimit"
      : /zugriff verweigert|access denied/i.test(meldung)
      ? "zugriff"
      : null;
    eintraege.push({
      eingang,
      importzeit: !Number.isFinite(stempel),
      kennung,
      bericht,
      gruppe: code ? ursprung + ":" + code : null,
    });
  }
  if (/^\| Kennung \| ua-[0-9a-f]{32} \|$/im.test(text)) {
    const id = text.match(/^\| Kennung \| (ua-[0-9a-f]{32}) \|$/im)[1];
    const kopf = text.split("**Letzte Log-Zeilen**")[0];
    const grund = kopf.match(/^\*\*Erkannter Fehler:\*\* (.+)$/m)?.[1] || "";
    const fehler = kopf.split("**Fehlgeschlagene Updates**")[1]?.trim() || "";
    aufnehmen(
      grund.match(/^\d{4}-\d\d-\d\d \d\d:\d\d:\d\d/)?.[0],
      (grund + " " + fehler).trim() || text,
      null,
      id,
      text.replaceAll(id, "<Kennung>"),
    );
  } else if (text.startsWith("[") && !/^\[\d{4}-/.test(text)) {
    const daten = JSON.parse(text);
    if (!Array.isArray(daten)) throw Error();
    for (const z of daten) {
      if (z?.stufe === "Fehler" && typeof z.quelle === "string") aufnehmen(z.zeit, z.meldung, z.quelle);
    }
  } else {
    for (const zeile of text.split("\n")) {
      const treffer = zeile.match(/^\[(\d{4}-\d\d-\d\d \d\d:\d\d:\d\d(?: UTC)?)\] (.+)$/);
      if (!treffer) continue;
      const m = treffer[2].replace(/\b0 fehlgeschlagen/gi, "");
      if (
        /^(fehler\b|absturz\b)|mit fehlern|unerwarteter fehler|nicht geklappt|konnte nicht|nicht gespeichert|fehlgeschlagen/i
          .test(m)
      ) {
        aufnehmen(treffer[1], treffer[2]);
      }
    }
  }
  return eintraege;
}

function lokalLesen(eintraege, jetzt = Date.now()) {
  const gruppen = new Map(), tage = {}, ids = new Set();
  for (const e of eintraege) {
    if (e.eingang < jetzt - 30 * 86400000 || e.eingang > jetzt) continue;
    if (!gruppen.has(e.gruppe)) gruppen.set(e.gruppe, []);
    gruppen.get(e.gruppe).push(e);
    const datum = new Date(e.eingang).toISOString().slice(0, 10);
    tage[datum] = (tage[datum] || 0) + 1;
    if (e.kennung) ids.add(e.kennung);
  }
  return {
    stand: jetzt,
    tage,
    details: true,
    kennungen: ids.size,
    gruppen: [...gruppen].map(([gruppe, zeilen]) => {
      zeilen.sort((a, b) => b.eingang - a.eingang);
      return {
        gruppe,
        zeilen,
        kennungen: new Set(zeilen.map((e) => e.kennung).filter(Boolean)).size,
        zuletzt: zeilen[0].eingang,
        anzahl: zeilen.length,
      };
    }),
  };
}
