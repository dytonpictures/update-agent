"use strict";
const $ = (id) => document.getElementById(id);
const config = window.konfiguration;
const demo = config.demo === true;
const basis = demo ? "" : "https://" + config.projekt + ".supabase.co";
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
function beispiel() {
  const heute = Date.now();
  const werte = [2, 4, 1, 3, 6, 5, 3, 4, 6, 2, 4, 5, 7, 3, 4, 3, 1, 2, 6, 8, 4, 3, 6, 2, 3, 5, 8, 6, 7, 4];
  const tage = Object.fromEntries(werte.map((n, i) => [datum(heute - (29 - i) * tag), n]));
  const gruppen = [
    ["windows:0x80070643", 34, 18, 0.2, 101],
    ["winget:0x80070005", 27, 11, 1.3, 102],
    ["agent:konfiguration", 19, 8, 2.1, 103],
    ["office:zeitlimit", 15, 5, 4, null],
    ["choco:zugriff", 12, 2, 11, null],
    ["windows:0x80070070", 8, 2, 21, null],
    ["winget:0x80070002", 6, 1, 27, null],
    [null, werte.reduce((a, b) => a + b) - 121, 4, 0.6, null],
  ].map(([gruppe, anzahl, kennungen, h, issue]) => ({
    gruppe,
    anzahl,
    kennungen,
    zuletzt: heute - h * 3600000,
    issue,
  }));
  return { stand: heute, tage, gruppen, kennungen: 36, details: true };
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
  const status = g.issue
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
  if (!reihen.length) $("liste").append(element("p", "Keine passenden Meldungen gefunden."));
}
function zeichnen() {
  const { stand, gruppen, tage } = daten;
  $("gesamt").textContent = gruppen.reduce((sum, g) => sum + g.anzahl, 0);
  $("gruppen").textContent = gruppen.filter((g) => g.gruppe).length;
  $("offen").textContent = (gruppen.find((g) => !g.gruppe)?.anzahl || 0) + " Berichte ohne Zuordnung";
  $("issues").textContent = gruppen.filter((g) => g.issue).length;
  $("personen").textContent = daten.kennungen;
  $("stand").textContent = "Letzte 30 Tage · Stand " + lokal(stand) + " Uhr";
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
  $("abmelden").hidden = demo;
  $("inhalt").hidden = false;
  $("modus").textContent = demo ? "Beispieldaten" : "Supabase";
}
async function laden() {
  const start = sitzung;
  $("laden").disabled = true;
  hinweis("");
  try {
    const neu = demo ? beispiel() : await api("/rest/v1/rpc/ua_uebersicht", {});
    if (start !== sitzung) return;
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
  $("quelle").textContent = g.quelleText + " · " + g.anzahl + " Berichte · " + g.kennungen + " Kennungen";
  $("info").textContent = g.issue
    ? "Diese Gruppe ist mit GitHub verknüpft. Der aktuelle Bearbeitungsstand steht im Issue."
    : !g.gruppe
    ? "Diese Berichte können verschiedene Ursachen haben. Sie lösen gemeinsam kein Issue aus."
    : g.kennungen >= 3
    ? "Die Meldeschwelle wurde erreicht. Der stündliche Abgleich steht noch aus."
    : "Weitere benötigte Kennungen bis zur Meldeschwelle · " + (3 - g.kennungen);
  $("link").hidden = demo || !Number.isSafeInteger(g.issue);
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
    const r = demo
      ? {
        eingang: g.zuletzt - i * 3600000,
        bericht: "**Was ist passiert?**\nBeispielbericht " + (i + 1) +
          " · Beim Prüfen der Updates wurde eine Meldung angezeigt.\n\n**Erkannter Fehler:** " + g.name +
          "\n\n| Version | 0.5.0 |\n| Windows | 11 |\n| Architektur | x64 |\n\n**Letzte Log-Zeilen**\n" +
          g.quelleText + " · Testdaten",
      }
      : await api("/rest/v1/rpc/ua_einzelbericht", { p_gruppe: g.gruppe, p_index: i, p_stand: daten.stand });
    if (nr !== anfrage || !$("detail").open) return;
    if (r) {
      $("original").hidden = false;
      lesbar(r.bericht);
    } else $("auszug").textContent = "Bericht nicht mehr vorhanden. Bitte Übersicht aktualisieren.";
    $("zeit").textContent = r ? lokal(r.eingang) + " Uhr" : "";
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
if (demo) {
  $("modus").className = "demo";
  laden();
} else beenden();
