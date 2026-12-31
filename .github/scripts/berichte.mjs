// Der Worker bekommt nur Gruppenzähler. Kein Zugriff auf Meldungstexte oder Kennungen.
export async function abgleichen(env, abruf = fetch) {
  const { REPORT_PROJECT_REF: ref, REPORT_WORKER_TOKEN: token, GITHUB_TOKEN: github } = env;
  if (!/^[a-z0-9]{20}$/.test(ref ?? "") || !github || !token || token.length < 32) {
    throw Error("Konfiguration prüfen");
  }
  const ziel = "https://" + ref + ".supabase.co/functions/v1/reports/";
  const repo = "https://api.github.com/repos/dytonpictures/update-agent/issues";
  async function senden(url, headers, body) {
    const res = await abruf(url, {
      method: body ? "POST" : "GET",
      headers: { ...headers, "Content-Type": "application/json" },
      body: JSON.stringify(body),
      redirect: "error",
      signal: AbortSignal.timeout(20000),
    });
    if (!res.ok) throw Error("Abruf fehlgeschlagen (HTTP " + res.status + ")");
    return res.status === 204 ? null : res.json();
  }
  const worker = { "x-worker-token": token };
  const auth = { Authorization: "Bearer " + github };
  const auftrag = await senden(ziel + "abholen", worker, {});
  if (!auftrag) return;
  const { gruppe, kennungen, meldungen, ticket } = auftrag;
  if (
    typeof gruppe !== "string" ||
    !/^(winget|windows|office|choco|agent):(0x[89A-F][0-9A-F]{7}|konfiguration|zeitlimit|zugriff)$/.test(gruppe) ||
    !Number.isSafeInteger(kennungen) || kennungen < 3 || !Number.isSafeInteger(meldungen) || meldungen < kennungen
  ) {
    throw Error("Ungültige Gruppe");
  }
  const marker = "<!-- update-agent:" + gruppe + " -->";
  // Auch geschlossene Issues berücksichtigen, falls die vorherige Bestätigung verloren ging.
  let nummer;
  for (let seite = 1;; seite++) {
    const liste = await senden(
      repo + "?state=all&creator=github-actions%5Bbot%5D&per_page=100&page=" + seite,
      auth,
    );
    if (!Array.isArray(liste)) throw Error("Ungültige Issue-Liste");
    nummer = liste.find((i) =>
      !i.pull_request && i.user?.login === "github-actions[bot]" && i.body?.includes(marker)
    )?.number;
    if (nummer || liste.length < 100) break;
  }
  if (!nummer) {
    const [quelle, code] = gruppe.split(":");
    const titel = {
      windows: "Windows Update",
      agent: "Update-Agent",
      choco: "Chocolatey",
      office: "Office",
      winget: "WinGet",
    }[quelle];
    const grund = ({
      konfiguration: "Einstellungen nicht lesbar",
      zeitlimit: "Zeitlimit überschritten",
      zugriff: "Zugriff verweigert",
    })[code] ?? code;
    const neu = await senden(repo, auth, {
      title: titel + " – wiederholter Fehler " + grund,
      body: marker + "\n\nBei Erreichen der Meldeschwelle lagen **" + meldungen +
        " Berichte von " + kennungen + " unterschiedlichen Kennungen** innerhalb von 30 Tagen vor.\n\n" +
        "Betroffen ist " + titel + " mit Fehlermerkmal `" + grund +
        "`. Bitte Ursache und Reproduzierbarkeit prüfen. " +
        "Die einzelnen Berichte sind privat.",
    });
    nummer = neu.number;
  }
  await senden(ziel + "zuordnen", worker, { ticket, issue: nummer });
}

if (process.argv[1]?.endsWith("/berichte.mjs")) await abgleichen(process.env);
