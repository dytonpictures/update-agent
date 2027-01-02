"use strict";
const $ = (id) => document.getElementById(id);
const config = window.konfiguration;
const offline = config.offline === true;
const basis = offline ? "" : "https://" + config.projekt + ".supabase.co";
const tag = 86400000;
const datum = (zeit) => new Date(zeit).toISOString().slice(0, 10);
const lokal = (zeit) =>
  new Date(zeit).toLocaleString("de-DE", {
    day: "2-digit",
    month: "2-digit",
    hour: "2-digit",
    minute: "2-digit",
  });
const beschreibung = {
  "HTTP 404": "Download nicht gefunden",
  "0x80070005": "Zugriff verweigert",
  "0x80070002": "Datei nicht gefunden",
  "0x80070070": "Zu wenig Speicherplatz",
  "0x80072EE2": "Zeitüberschreitung beim Verbindungsaufbau",
  "0x80070643": "Installation fehlgeschlagen",
  konfiguration: "Einstellungen nicht lesbar",
  zugriff: "Zugriff verweigert",
  zeitlimit: "Zeitlimit überschritten",
};
const quellen = {
  winget: "WinGet",
  windows: "Windows Update",
  choco: "Chocolatey",
  agent: "Update-Agent",
  office: "Microsoft Office",
};
const lokaleDaten = new Map();
function importieren(text) {
  if (!offline || text.length > 6 * 1024 * 1024) throw Error();
  const neu = einlesen(text);
  if (!neu.length) throw Error();
  const vorher = lokaleDaten.size;
  if (vorher + neu.length > 20000) throw Error();
  for (const e of neu) {
    const schluessel = JSON.stringify([e.importzeit ? null : e.eingang, e.kennung, e.bericht]);
    if (!lokaleDaten.has(schluessel)) lokaleDaten.set(schluessel, e);
  }
  return lokaleDaten.size - vorher;
}
let token, daten, auswahl, index, ablauf, anfrage = 0, sitzung = 0;
function element(art, text, klasse) {
  const e = document.createElement(art);
  if (text != null) e.textContent = text;
  if (klasse) e.className = klasse;
  return e;
}
function hinweis(text) {
  $("hinweis").textContent = text;
  $("hinweis").hidden = !text;
}
function beenden() {
  clearTimeout(ablauf);
  sitzung++;
  token = daten = auswahl = null;
  $("detail").close();
  $("auszug").replaceChildren();
  for (
    const id of [
      "gesamt",
      "personen",
      "gruppen",
      "offen",
      "issues",
      "stand",
      "name",
      "quelle",
      "info",
      "zeit",
      "position",
      "link",
    ]
  ) $(id).textContent = "";
  $("bericht").textContent = "";
  $("liste").replaceChildren();
  $("diagramm").replaceChildren();
  $("inhalt").hidden = $("abmelden").hidden = true;
  $("login").hidden = false;
  $("suche").value = $("status").value = "";
  $("modus").textContent = "Anmeldung";
  hinweis("");
}
async function api(pfad, body) {
  const start = sitzung;
  const auth = token ? { Authorization: "Bearer " + token } : {};
  const r = await fetch(basis + pfad, {
    method: "POST",
    headers: { ...auth, apikey: config.key, "Content-Type": "application/json" },
    body: JSON.stringify(body),
    cache: "no-store",
    redirect: "error",
    signal: AbortSignal.timeout(15000),
  });
  if (start !== sitzung) throw Error();
  if (!r.ok) {
    if ([401, 403].includes(r.status)) beenden();
    throw Error();
  }
  return r.status === 204 ? null : r.json();
}
function gruppe(g) {
  const [quelle, code] = (g.gruppe || "").split(":");
  const name = !g.gruppe ? "Ohne eindeutige Zuordnung" : beschreibung[code] || "Fehler " + code;
  const quelleText = g.gruppe
    ? (quellen[quelle] || quelle) + (code.startsWith("0x") ? " · " + code : "")
    : "Manuelle Prüfung";
  const status = offline
    ? "Lokal"
    : g.issue
    ? "Issue erstellt"
    : !g.gruppe
    ? "Ungeklärt"
    : g.kennungen >= 3
    ? "Issue ausstehend"
    : "In Beobachtung";
  return { ...g, name, quelleText, status };
}
function liste() {
  const suchwort = $("suche").value.trim().toLowerCase();
  const reihen = daten.gruppen.map(gruppe).filter((g) =>
    (!$("status").value || $("status").value === g.status) &&
    [g.name, g.quelleText, g.gruppe, g.issue ? "#" + g.issue : ""].join(" ").toLowerCase().includes(suchwort)
  );
  reihen.sort((a, b) =>
    $("sort").selectedIndex ? new Date(b.zuletzt) - new Date(a.zuletzt) : b.anzahl - a.anzahl
  );
  $("treffer").textContent = reihen.length;
  $("liste").replaceChildren();
  for (const g of reihen) {
    const zeile = element("button", null, "raster");
    const titel = element("span");
    titel.append(element("strong", g.name), element("small", g.quelleText));
    const status = element("b", g.issue ? "Issue #" + g.issue : g.status);
    status.dataset.s = g.status;
    zeile.append(
      titel,
      element("span", g.anzahl),
      element("span", g.kennungen),
      element("span", lokal(g.zuletzt)),
      status,
      element("span", "›"),
    );
    zeile.onclick = () => details(g);
    $("liste").append(zeile);
  }
  if (!reihen.length) {
    $("liste").append(element(
      "p",
      daten.gruppen.length ? "Keine passenden Meldungen gefunden." : "Keine Meldungen in den letzten 30 Tagen.",
    ));
  }
}
function zeichnen() {
  const { stand, gruppen, tage } = daten;
  $("gesamt").textContent = gruppen.reduce((sum, g) => sum + g.anzahl, 0);
  $("gruppen").textContent = gruppen.filter((g) => g.gruppe).length;
  $("offen").textContent = (gruppen.find((g) => !g.gruppe)?.anzahl || 0) + " Berichte ohne Zuordnung";
  $("issues").textContent = gruppen.filter((g) => g.issue).length;
  $("personen").textContent = daten.kennungen;
  $("stand").textContent = "Letzte 30 Tage · Stand " + lokal(stand) + " Uhr";
  document.querySelector(".verlauf").hidden = !gruppen.length;
  if (offline) {
    $("issues").textContent = "–";
    $("personen").textContent = daten.kennungen || "–";
    $("leeren").disabled = !lokaleDaten.size;
  }
  const chart = $("diagramm");
  chart.replaceChildren();
  const max = Math.max(3, Math.ceil(Math.max(0, ...Object.values(tage)) / 3) * 3);
  const ende = new Date(stand).getTime();
  const distanz = Object.hasOwn(tage, datum(ende - 30 * tag)) ? 30 : 29;
  for (let i = 0; i <= distanz; i++) {
    const d = datum(ende - (distanz - i) * tag);
    const anzahl = tage[d] || 0;
    const text = d.slice(8) + "." + d.slice(5, 7) + ".";
    const bar = element("button", null, "saeule");
    bar.title = text + " · " + anzahl + " Berichte";
    bar.setAttribute("aria-label", bar.title);
    bar.style.height = Math.max(1, 100 * anzahl / max) + "%";
    if (!anzahl) bar.style.background = "#d8e6e5";
    if ((i % 5 === 0 && i < distanz - 2) || i === distanz) bar.append(element("span", text));
    bar.onfocus = bar.onmouseenter = bar.onclick = () => {
      $("tageswert").textContent = bar.title + " UTC";
    };
    bar.onmouseleave = bar.onblur = () => {
      $("tageswert").textContent = "Pro Tag · UTC";
    };
    chart.append(bar);
  }
  for (let i = 0; i < 4; i++) {
    const label = element("span", max * i / 3, "achse");
    label.style.bottom = 100 * i / 3 + "%";
    chart.append(label);
  }
  liste();
  $("login").hidden = true;
  $("abmelden").hidden = offline;
  $("inhalt").hidden = false;
  $("modus").textContent = offline ? "Lokal · ohne Upload" : "Supabase";
}
async function laden() {
  const start = sitzung;
  $("laden").disabled = true;
  hinweis("");
  try {
    const neu = offline ? lokalLesen(lokaleDaten.values()) : await api("/rest/v1/rpc/ua_uebersicht", {});
    if (start !== sitzung) return;
    $("ergebnis").textContent = "";
    daten = neu;
    zeichnen();
  } catch {
    if (start === sitzung) beenden();
    hinweis("Übersicht nicht verfügbar. Bitte Anmeldung und Lesefreigabe prüfen.");
  } finally {
    $("laden").disabled = false;
  }
}
function details(g) {
  auswahl = g;
  $("name").textContent = g.name;
  $("quelle").textContent = g.quelleText + " · " + g.anzahl + (offline ? " Einträge" : " Berichte") +
    (offline && !g.kennungen ? " · Ohne Kennung" : " · " + g.kennungen + " Kennungen");
  $("info").textContent = offline
    ? "Nur lokal eingelesen. Es wurde kein GitHub-Issue erstellt."
    : g.issue
    ? "Diese Gruppe ist mit GitHub verknüpft. Der aktuelle Bearbeitungsstand steht im Issue."
    : !g.gruppe
    ? "Diese Berichte können verschiedene Ursachen haben. Sie lösen gemeinsam kein Issue aus."
    : g.kennungen >= 3
    ? "Die Meldeschwelle wurde erreicht. Der stündliche Abgleich steht noch aus."
    : "Weitere benötigte Kennungen bis zur Meldeschwelle · " + (3 - g.kennungen);
  $("link").hidden = offline || !Number.isSafeInteger(g.issue);
  $("link").textContent = "Issue #" + g.issue + " auf GitHub öffnen ↗";
  $("link").href = "https://github.com/dytonpictures/update-agent/issues/" + Number(g.issue);
  $("texte").hidden = !daten.details;
  $("schutz").textContent = daten.details
    ? "Vertraulich. Freitext kann persönliche Angaben enthalten."
    : "Dieses Konto darf nur die Übersicht lesen.";
  $("detail").showModal();
  if (daten.details) eintrag(0);
}
function lesbar(text) {
  const feld = $("auszug");
  feld.replaceChildren();
  $("original").open = false;
  $("bericht").textContent = text;
  const kopf = text.replaceAll("\r", "").split("**Letzte Log-Zeilen**")[0];
  const beschreibung = kopf.split("**Was ist passiert?**")[1]?.split(/\*\*|\n\|/)[0]?.trim();
  const fehler = kopf.match(/^\*\*Erkannter Fehler:\*\* (.+)$/m)?.[1];
  const pakete = kopf.split("**Fehlgeschlagene Updates**")[1]?.trim();
  const system = [...kopf.matchAll(/^\| (Version|Windows|Architektur) \| (.+) \|$/gm)].map(([, k, v]) =>
    k + " " + v
  );
  if (system.length) feld.append(element("p", system.join(" · "), "system"));
  if (beschreibung && beschreibung !== "(bitte kurz beschreiben)") feld.append(element("p", beschreibung));
  if (fehler) feld.append(element("strong", "Erkannter Fehler"), element("p", fehler));
  if (pakete) feld.append(element("strong", "Fehlgeschlagene Updates"), element("p", pakete));
  if (!feld.childElementCount) $("original").open = true;
}

async function eintrag(i) {
  const nr = ++anfrage;
  index = i;
  const g = auswahl;
  $("position").textContent = (i + 1) + " von " + g.anzahl;
  $("zurueck").disabled = i === 0;
  $("weiter").disabled = i + 1 >= g.anzahl;
  $("auszug").textContent = "Wird geladen …";
  $("original").hidden = true;
  $("bericht").textContent = "";
  $("zeit").textContent = "";
  try {
    const r = offline
      ? g.zeilen[i]
      : await api("/rest/v1/rpc/ua_einzelbericht", { p_gruppe: g.gruppe, p_index: i, p_stand: daten.stand });
    if (nr !== anfrage || !$("detail").open) return;
    if (r) {
      $("original").hidden = false;
      lesbar(r.bericht);
    } else $("auszug").textContent = "Bericht nicht mehr vorhanden. Bitte Übersicht aktualisieren.";
    $("zeit").textContent = r ? (r.importzeit ? "Eingelesen am " : "") + lokal(r.eingang) + " Uhr" : "";
  } catch {
    if (nr === anfrage) $("auszug").textContent = "Einzelbericht nicht verfügbar.";
  }
}
$("detail").onclose = () => {
  anfrage++;
  $("auszug").replaceChildren();
  $("bericht").textContent = "";
  auswahl = null;
};
$("schliessen").onclick = () => $("detail").close();
$("zurueck").onclick = () => eintrag(index - 1);
$("weiter").onclick = () => eintrag(index + 1);
$("laden").onclick = laden;
$("suche").oninput = $("status").onchange = $("sort").onchange = liste;
$("abmelden").onclick = () => {
  const abmeldung = api("/auth/v1/logout?scope=local", {}).catch(() => {});
  beenden();
  return abmeldung;
};
document.querySelector("form").onsubmit = async (e) => {
  e.preventDefault();
  const form = e.target;
  const knopf = form.querySelector("button");
  knopf.disabled = true;
  hinweis("");
  try {
    const auth = await api("/auth/v1/token?grant_type=password", {
      email: form.email.value.trim(),
      password: form.passwort.value,
    });
    if (!auth.access_token || !Number.isFinite(auth.expires_in)) throw Error();
    token = auth.access_token;
    ablauf = setTimeout(beenden, Math.min(auth.expires_in, 1800) * 1000);
    await laden();
  } catch {
    hinweis("Anmeldung fehlgeschlagen. Bitte Zugangsdaten prüfen.");
  } finally {
    form.reset();
    knopf.disabled = false;
  }
};
if (offline) {
  $("import").hidden = false;
  document.querySelector(".zahlen span").textContent = "Fehlereinträge";
  document.querySelector(".verlauf h2").textContent = "Fehler im Zeitverlauf";
  document.querySelector(".kopf span:nth-child(2)").textContent = "Einträge";
  document.querySelector("#texte h3").textContent = "Einträge";
  $("laden").hidden = true;
  $("status").hidden = true;
  $("fuss").textContent =
    "Lokale Einträge bleiben bis zum Neuladen im Arbeitsspeicher. Bei fehlendem Datum zählt der Zeitpunkt des Einlesens.";
  $("issueText").textContent = "Lokal deaktiviert";
  $("kennungText").textContent = "Nur aus Fehlerberichten";
  $("leeren").onclick = () => {
    lokaleDaten.clear();
    $("eingabe").value = $("suche").value = "";
    laden();
  };
  $("einfuegen").onclick = () => {
    try {
      const n = importieren($("eingabe").value);
      $("eingabe").value = "";
      laden();
      $("ergebnis").textContent = n ? "Bericht eingelesen." : "Bereits eingelesen.";
    } catch {
      hinweis("Keine Fehlermeldung erkannt. Bitte den vollständigen Bericht inklusive Kennungszeile einfügen.");
    }
  };
  $("dateien").onchange = async (e) => {
    let n = 0, fehler = 0;
    const dateien = [...e.target.files];
    e.target.value = "";
    if (dateien.reduce((sum, f) => sum + f.size, 0) > 12 * 1024 * 1024) {
      hinweis("Bitte höchstens 12 MiB auf einmal auswählen.");
      return;
    }
    for (const f of dateien) {
      try {
        n += importieren(await f.text());
      } catch {
        fehler++;
      }
    }
    await laden();
    $("ergebnis").textContent = "Neue Einträge · " + n +
      (fehler ? " · Nicht lesbar oder ohne Fehler · " + fehler : "");
  };
  laden();
} else beenden();
