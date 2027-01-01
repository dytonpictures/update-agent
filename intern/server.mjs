import { createServer } from "node:http";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";

const { SUPABASE_PROJECT_REF: projekt, SUPABASE_PUBLISHABLE_KEY: key, DEMO, PORT } = process.env;
const demo = DEMO === "1";
if (
  !demo && (!/^[a-z0-9]{20}$/.test(projekt || "") || !/^sb_publishable_[a-zA-Z0-9_-]{16,}$/.test(key || ""))
) {
  throw Error("Supabase-Projekt und öffentlichen Publishable Key setzen. Testdaten nur mit DEMO=1.");
}
const dateien = new Map();
for (const name of ["index.html", "stil.css", "app.js"]) {
  dateien.set(name, readFileSync(new URL(name, import.meta.url), "utf8"));
}
dateien.set("config.js", "window.konfiguration=" + JSON.stringify(demo ? { demo } : { projekt, key }) + ";");
const verbindung = demo ? "'none'" : "https://" + projekt + ".supabase.co";
const csp = "default-src 'none'; script-src 'self'; style-src 'self' 'unsafe-inline'; connect-src " +
  verbindung + "; base-uri 'none'; form-action 'none'; frame-ancestors 'none'";
if (process.argv[2] === "build") {
  const ziel = new URL("dist/", import.meta.url);
  mkdirSync(ziel, { recursive: true });
  for (const [name, text] of dateien) writeFileSync(new URL(name, ziel), text);
} else {
  createServer((req, res) => {
    const pfad = req.url.split("?")[0];
    const name = pfad === "/" ? "index.html" : pfad.slice(1);
    if (!dateien.has(name) || !["GET", "HEAD"].includes(req.method)) return res.writeHead(404).end();
    const typ = name.endsWith(".js") ? "text/javascript" : name.endsWith(".css") ? "text/css" : "text/html";
    res.writeHead(200, {
      "Content-Type": typ + "; charset=utf-8",
      "Cache-Control": "no-store",
      "X-Content-Type-Options": "nosniff",
      "Content-Security-Policy": csp,
      "Referrer-Policy": "no-referrer",
    });
    res.end(dateien.get(name));
  }).listen(Number(PORT || 3000), "0.0.0.0");
}
