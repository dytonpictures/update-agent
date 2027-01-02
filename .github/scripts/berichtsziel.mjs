// Nur für die nachträgliche Aktivierung eines bestehenden Releases.
import { createPrivateKey, createPublicKey, sign } from "node:crypto";
import { readFileSync, writeFileSync } from "node:fs";

const tag = process.env.GITHUB_REF_NAME;
if (!/^v[0-9]+\.[0-9]+\.[0-9]+(?:-early)?$/.test(tag ?? "")) throw Error("Release-Tag prüfen");
const projekt = process.env.REPORT_PROJECT_REF;
if (!/^[a-z0-9]{20}$/.test(projekt ?? "")) throw Error("Projektkennung prüfen");
const seed = Buffer.from(process.env.UPDATE_SIGNING_KEY.trim(), "base64");
if (seed.length !== 32) throw Error("Signaturschlüssel prüfen");
// PKCS#8 für den Ed25519-Seed aus dem bestehenden Release-Prozess (RFC 8410).
const key = createPrivateKey({
  key: Buffer.concat([Buffer.from("302e020100300506032b657004220420", "hex"), seed]),
  format: "der",
  type: "pkcs8",
});
const pub = Buffer.from(readFileSync("update-signing-key.pub", "utf8").trim(), "base64");
if (!createPublicKey(key).export({ format: "der", type: "spki" }).subarray(-32).equals(pub)) {
  throw Error("Schlüssel passt nicht zur Version");
}
const daten = Buffer.from(`update-agent/reports/${tag}/${projekt}`);
const signatur = sign(null, daten, key).toString("base64");
writeFileSync("berichte.json", JSON.stringify({ projekt, signatur }), { flag: "wx" });
