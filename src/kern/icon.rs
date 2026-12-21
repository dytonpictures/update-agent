//! Programmsymbol (Schild mit Haken), PNG-Encoder und Windows-Ressource (.res).
//!
//! Nur Standardbibliothek: Diese Datei wird auch von `build.rs` eingebunden, damit das in die EXE
//! eingebettete Symbol und das zur Laufzeit gezeichnete (Fenster, Tray, Benachrichtigung) gleich sind.

/// Farbe mit Deckkraft, Kanäle 0..1.
type Rgba = [f32; 4];

const WHITE: Rgba = [1.0, 1.0, 1.0, 1.0];

fn hex(h: u32) -> Rgba {
    let c = |s: u32| ((h >> s) & 255) as f32 / 255.0;
    [c(16), c(8), c(0), 1.0]
}

fn mix(a: Rgba, b: Rgba, t: f32) -> Rgba {
    let t = t.clamp(0.0, 1.0);
    [0, 1, 2, 3].map(|i| a[i] + (b[i] - a[i]) * t)
}

/// `src` über `dst` legen.
fn over(dst: Rgba, src: Rgba) -> Rgba {
    let a = src[3] + dst[3] * (1.0 - src[3]);
    if a <= 0.0 {
        return [0.0; 4];
    }
    let ch = |i: usize| (src[i] * src[3] + dst[i] * dst[3] * (1.0 - src[3])) / a;
    [ch(0), ch(1), ch(2), a]
}

fn dist(x: f32, y: f32, cx: f32, cy: f32) -> f32 {
    ((x - cx).powi(2) + (y - cy).powi(2)).sqrt()
}

/// Liegt (x, y) im Rechteck (x0, y0)–(x1, y1) mit Eckradius r?
fn in_round_rect(x: f32, y: f32, (x0, y0, x1, y1): (f32, f32, f32, f32), r: f32) -> bool {
    let cx = x.clamp(x0 + r, x1 - r);
    let cy = y.clamp(y0 + r, y1 - r);
    (x0..=x1).contains(&x) && (y0..=y1).contains(&y) && dist(x, y, cx, cy) <= r
}

/// Abstand von (x, y) zur Strecke a–b.
fn dist_segment(x: f32, y: f32, (ax, ay): (f32, f32), (bx, by): (f32, f32)) -> f32 {
    let (px, py, dx, dy) = (x - ax, y - ay, bx - ax, by - ay);
    let t = ((px * dx + py * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
    dist(px, py, dx * t, dy * t)
}

/// Farbe an einer Stelle des Symbols; x, y von 0 bis 1 (y nach unten).
fn shade(x: f32, y: f32, badge: bool) -> Rgba {
    let mut c = [0.0; 4];
    // Abgerundetes Quadrat mit grün-türkisem Verlauf und leichtem Glanz oben
    if in_round_rect(x, y, (0.04, 0.04, 0.96, 0.96), 0.22) {
        c = mix(hex(0x2FD3B0), hex(0x0B7F72), y);
        if y < 0.45 && in_round_rect(x, y, (0.07, 0.07, 0.93, 0.93), 0.19) {
            c = mix(c, WHITE, 0.08 * (1.0 - y / 0.45));
        }
    }
    // Weißes Schild: oben abgerundet, unten spitz
    let upper = y <= 0.56 && in_round_rect(x, y, (0.23, 0.18, 0.77, 0.70), 0.06);
    let lower = y > 0.55 && y <= 0.86 && (x - 0.5).abs() <= 0.27 * ((0.86 - y) / 0.31).powf(0.8);
    if upper || lower {
        c = over(c, WHITE);
    }
    // Haken
    let tick = dist_segment(x, y, (0.36, 0.50), (0.46, 0.60)).min(dist_segment(x, y, (0.46, 0.60), (0.65, 0.38)));
    if tick < 0.045 {
        c = over(c, hex(0x0E8F7E));
    }
    // Oranger Punkt: Updates verfügbar / Neustart nötig
    if badge {
        let r = dist(x, y, 0.80, 0.80);
        if r <= 0.19 {
            c = over(c, WHITE);
        }
        if r <= 0.15 {
            c = over(c, hex(0xFF8A00));
        }
    }
    c
}

/// Symbol als RGBA-Pixel (Zeile für Zeile), geglättet durch 6×6 Abtastpunkte je Pixel.
pub fn rgba(size: u32, badge: bool) -> Vec<u8> {
    const SS: u32 = 6;
    let mut out = Vec::with_capacity((size * size * 4) as usize);
    for py in 0..size {
        for px in 0..size {
            let (mut sum, mut alpha) = ([0.0f32; 3], 0.0f32);
            for sy in 0..SS {
                for sx in 0..SS {
                    let x = (px as f32 + (sx as f32 + 0.5) / SS as f32) / size as f32;
                    let y = (py as f32 + (sy as f32 + 0.5) / SS as f32) / size as f32;
                    let c = shade(x, y, badge);
                    for (s, ch) in sum.iter_mut().zip(c) {
                        *s += ch * c[3];
                    }
                    alpha += c[3];
                }
            }
            let to_u8 = |v: f32| (v * 255.0).round().clamp(0.0, 255.0) as u8;
            if alpha > 0.0 {
                out.extend(sum.map(|s| to_u8(s / alpha)));
                out.push(to_u8(alpha / (SS * SS) as f32));
            } else {
                out.extend([0, 0, 0, 0]);
            }
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Minimaler PNG-Encoder (RGBA, unkomprimiert)
// ---------------------------------------------------------------------------

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

fn adler32(data: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for &x in data {
        a = (a + u32::from(x)) % 65521;
        b = (b + a) % 65521;
    }
    (b << 16) | a
}

fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    let mut c = kind.to_vec();
    c.extend_from_slice(data);
    out.extend_from_slice(&c);
    out.extend_from_slice(&crc32(&c).to_be_bytes());
}

/// RGBA-Pixel (Zeile für Zeile) als PNG-Datei.
pub fn png_rgba(width: u32, height: u32, rgba: &[u8]) -> Vec<u8> {
    // Rohdaten: pro Zeile ein Filter-Byte (0 = keiner) + Pixel
    let mut raw = Vec::with_capacity((height * (width * 4 + 1)) as usize);
    for row in rgba.chunks((width * 4) as usize).take(height as usize) {
        raw.push(0);
        raw.extend_from_slice(row);
    }
    // zlib mit "stored"-Blöcken (keine Kompression nötig)
    let mut z = vec![0x78, 0x01];
    let mut blocks = raw.chunks(65_535).peekable();
    while let Some(block) = blocks.next() {
        z.push(u8::from(blocks.peek().is_none()));
        let len = block.len() as u16;
        z.extend_from_slice(&len.to_le_bytes());
        z.extend_from_slice(&(!len).to_le_bytes());
        z.extend_from_slice(block);
    }
    z.extend_from_slice(&adler32(&raw).to_be_bytes());

    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&width.to_be_bytes());
    ihdr.extend_from_slice(&height.to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]); // 8 Bit, RGBA, Standard-Kompression/Filter, kein Interlace

    let mut png = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    chunk(&mut png, b"IHDR", &ihdr);
    chunk(&mut png, b"IDAT", &z);
    chunk(&mut png, b"IEND", &[]);
    png
}

// ---------------------------------------------------------------------------
// Windows-Ressource (.res) mit dem Programmsymbol – der MSVC-Linker nimmt sie direkt an.
// ---------------------------------------------------------------------------

// Die .res-Funktionen nutzt nur build.rs (und die Tests) – im Programm selbst bleiben sie ungenutzt.
#[allow(dead_code)]
const RT_ICON: u16 = 3;
#[allow(dead_code)]
const RT_GROUP_ICON: u16 = 14;

/// Ein Eintrag einer .res-Datei (Typ und Name als Nummern, Sprache neutral).
#[allow(dead_code)]
fn res_entry(out: &mut Vec<u8>, kind: u16, id: u16, flags: u16, data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_le_bytes()); // DataSize
    out.extend_from_slice(&32u32.to_le_bytes()); // HeaderSize
    out.extend_from_slice(&[0xFF, 0xFF]);
    out.extend_from_slice(&kind.to_le_bytes());
    out.extend_from_slice(&[0xFF, 0xFF]);
    out.extend_from_slice(&id.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes()); // DataVersion
    out.extend_from_slice(&flags.to_le_bytes()); // MemoryFlags
    out.extend_from_slice(&0u16.to_le_bytes()); // LanguageId (neutral)
    out.extend_from_slice(&0u32.to_le_bytes()); // Version
    out.extend_from_slice(&0u32.to_le_bytes()); // Characteristics
    out.extend_from_slice(data);
    while !out.len().is_multiple_of(4) {
        out.push(0);
    }
}

/// .res-Datei mit einer Symbolgruppe (ID 1) aus PNG-Bildern `(Kantenlänge, PNG)`.
#[allow(dead_code)]
pub fn icon_res(images: &[(u32, Vec<u8>)]) -> Vec<u8> {
    let mut out = Vec::new();
    res_entry(&mut out, 0, 0, 0, &[]); // Pflicht-Kopf: leerer Eintrag
    let mut group = vec![0, 0, 1, 0];
    group.extend_from_slice(&(images.len() as u16).to_le_bytes());
    for (i, (size, png)) in images.iter().enumerate() {
        let id = i as u16 + 1;
        res_entry(&mut out, RT_ICON, id, 0x1010, png);
        let side = if *size >= 256 { 0 } else { *size as u8 };
        group.extend_from_slice(&[side, side, 0, 0]);
        group.extend_from_slice(&1u16.to_le_bytes()); // Planes
        group.extend_from_slice(&32u16.to_le_bytes()); // Bits pro Pixel
        group.extend_from_slice(&(png.len() as u32).to_le_bytes());
        group.extend_from_slice(&id.to_le_bytes());
    }
    res_entry(&mut out, RT_GROUP_ICON, 1, 0x1030, &group);
    out
}

const RT_VERSION: u16 = 16;
#[allow(dead_code)]
const RT_MANIFEST: u16 = 24;

/// Anwendungsmanifest als .res-Eintrag (Ressource 1 vom Typ MANIFEST).
#[allow(dead_code)]
pub fn manifest_res() -> Vec<u8> {
    // Windows 10/11 und 8.1 als unterstützt melden (sonst gibt Windows Versionsabfragen alte Werte zurück),
    // lange Pfade erlauben. Erhöhte Rechte fordert die EXE nie selbst an.
    const XML: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <trustInfo xmlns="urn:schemas-microsoft-com:asm.v3">
    <security>
      <requestedPrivileges>
        <requestedExecutionLevel level="asInvoker" uiAccess="false"/>
      </requestedPrivileges>
    </security>
  </trustInfo>
  <compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1">
    <application>
      <supportedOS Id="{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}"/>
      <supportedOS Id="{1f676c76-80e1-4239-95bb-83d0f6d0da78}"/>
    </application>
  </compatibility>
  <application xmlns="urn:schemas-microsoft-com:asm.v3">
    <windowsSettings>
      <longPathAware xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">true</longPathAware>
    </windowsSettings>
  </application>
</assembly>
"#;
    let mut out = Vec::new();
    res_entry(&mut out, RT_MANIFEST, 1, 0x0030, XML.as_bytes());
    out
}

/// Zahlenteile einer Version `1.2.3` (Rest wie `-beta` wird ignoriert, fehlende Teile = 0).
fn version_parts(version: &str) -> [u16; 3] {
    let mut parts = [0u16; 3];
    for (slot, piece) in parts.iter_mut().zip(version.split('.')) {
        let digits: String = piece.chars().take_while(|c| c.is_ascii_digit()).collect();
        *slot = digits.parse().unwrap_or(0);
    }
    parts
}

fn utf16z(s: &str) -> Vec<u8> {
    s.encode_utf16().chain(Some(0)).flat_map(|u| u.to_le_bytes()).collect()
}

fn pad4(v: &mut Vec<u8>) {
    while !v.len().is_multiple_of(4) {
        v.push(0);
    }
}

/// Ein Knoten der Versionsressource: Länge, Wertlänge, Typ, Schlüssel, Wert, Kinder.
fn version_node(key: &str, value: &[u8], value_len: u16, text: bool, children: &[Vec<u8>]) -> Vec<u8> {
    let mut n = vec![0, 0];
    n.extend_from_slice(&value_len.to_le_bytes());
    n.extend_from_slice(&u16::from(text).to_le_bytes());
    n.extend_from_slice(&utf16z(key));
    pad4(&mut n);
    n.extend_from_slice(value);
    for child in children {
        pad4(&mut n);
        n.extend_from_slice(child);
    }
    let len = n.len() as u16;
    n[..2].copy_from_slice(&len.to_le_bytes());
    pad4(&mut n);
    n
}

fn version_string(key: &str, value: &str) -> Vec<u8> {
    let chars = value.encode_utf16().count() as u16 + 1;
    version_node(key, &utf16z(value), chars, true, &[])
}

/// Versionsressource (VERSIONINFO): Name und Herausgeber „Update-Agent“ für Task-Manager, Explorer
/// und Apps & Features. Wird an die Symbol-Ressource angehängt.
#[allow(dead_code)]
pub fn version_res(version: &str, description: &str) -> Vec<u8> {
    let [major, minor, patch] = version_parts(version);
    let ms = (u32::from(major) << 16) | u32::from(minor);
    let ls = u32::from(patch) << 16;
    let fixed: Vec<u8> = [
        0xFEEF_04BD, // Signatur
        0x0001_0000, // Strukturversion
        ms,
        ls, // Dateiversion
        ms,
        ls,      // Produktversion
        0x3F,    // FileFlagsMask
        0,       // FileFlags
        0x40004, // VOS_NT_WINDOWS32
        1,       // VFT_APP
        0,
        0,
        0,
    ]
    .iter()
    .flat_map(|v: &u32| v.to_le_bytes())
    .collect();
    let strings = [
        ("CompanyName", "Update-Agent"),
        ("FileDescription", description),
        ("FileVersion", version),
        ("InternalName", "update-agent"),
        ("OriginalFilename", "update-agent.exe"),
        ("ProductName", "Update-Agent"),
        ("ProductVersion", version),
    ]
    .map(|(k, v)| version_string(k, v));
    // 0x0407 = Deutsch, 0x04B0 = Unicode (Codepage 1200)
    let table = version_node("040704B0", &[], 0, true, &strings);
    let string_info = version_node("StringFileInfo", &[], 0, true, &[table]);
    let translation: Vec<u8> = [0x0407u16, 0x04B0].iter().flat_map(|v| v.to_le_bytes()).collect();
    let var = version_node("Translation", &translation, 4, false, &[]);
    let var_info = version_node("VarFileInfo", &[], 0, true, &[var]);
    let root = version_node("VS_VERSION_INFO", &fixed, 52, false, &[string_info, var_info]);
    let mut out = Vec::new();
    res_entry(&mut out, RT_VERSION, 1, 0x0030, &root);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_version_parts() {
        assert_eq!(version_parts("0.4.6"), [0, 4, 6]);
        assert_eq!(version_parts("1.2.3-beta"), [1, 2, 3]);
        assert_eq!(version_parts("2"), [2, 0, 0]);
    }

    #[test]
    fn builds_version_resource() {
        let res = version_res("0.4.6", "Update-Agent");
        let u32_at = |i: usize| u32::from_le_bytes(res[i..i + 4].try_into().unwrap());
        let u16_at = |i: usize| u16::from_le_bytes(res[i..i + 2].try_into().unwrap());
        assert_eq!(res.len() % 4, 0);
        let data_len = u32_at(0) as usize;
        assert_eq!(u16_at(10), RT_VERSION);
        assert_eq!(u16_at(14), 1, "Ressourcen-ID 1");
        let root = &res[32..32 + data_len];
        assert_eq!(
            u16::from_le_bytes([root[0], root[1]]) as usize,
            data_len,
            "Länge des Wurzelknotens"
        );
        assert_eq!(u16::from_le_bytes([root[2], root[3]]), 52, "VS_FIXEDFILEINFO");
        // Kopf (6) + "VS_VERSION_INFO\0" (32) = 38, auf 40 ausgerichtet
        let fixed = &root[40..92];
        assert_eq!(u32::from_le_bytes(fixed[0..4].try_into().unwrap()), 0xFEEF_04BD);
        assert_eq!(
            u32::from_le_bytes(fixed[8..12].try_into().unwrap()),
            4,
            "0.4 → MS = 0x00000004"
        );
        assert_eq!(
            u32::from_le_bytes(fixed[12..16].try_into().unwrap()),
            6 << 16,
            ".6 → LS"
        );
        let contains = |s: &str| root.windows(utf16z(s).len()).any(|w| w == utf16z(s).as_slice());
        for s in [
            "CompanyName",
            "Update-Agent",
            "ProductVersion",
            "0.4.6",
            "040704B0",
            "Translation",
        ] {
            assert!(contains(s), "{s} fehlt");
        }
    }

    fn px(img: &[u8], size: u32, x: u32, y: u32) -> [u8; 4] {
        let i = ((y * size + x) * 4) as usize;
        [img[i], img[i + 1], img[i + 2], img[i + 3]]
    }

    #[test]
    fn draws_shield_on_rounded_square() {
        let s = 64;
        let img = rgba(s, false);
        assert_eq!(img.len(), (s * s * 4) as usize);
        assert_eq!(
            px(&img, s, 0, 0)[3],
            0,
            "Ecke außerhalb des abgerundeten Quadrats ist durchsichtig"
        );
        assert_eq!(px(&img, s, 32, 16), [255, 255, 255, 255], "oben im Schild: weiß");
        let bg = px(&img, s, 6, 32);
        assert!(bg[1] > bg[0] && bg[3] == 255, "Hintergrund grün-türkis: {bg:?}");
    }

    #[test]
    fn badge_is_orange() {
        let s = 64;
        let p = px(&rgba(s, true), s, 51, 51);
        assert!(p[0] > 240 && p[1] > 120 && p[1] < 160 && p[2] < 20, "orange: {p:?}");
    }

    #[test]
    fn png_has_valid_structure() {
        let png = png_rgba(2, 1, &[255, 0, 0, 255, 0, 0, 255, 128]);
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
        assert_eq!(&png[12..16], b"IHDR");
        assert_eq!(&png[png.len() - 8..png.len() - 4], b"IEND");
    }

    #[test]
    fn checksums_match_reference_values() {
        assert_eq!(crc32(b"IEND"), 0xAE42_6082);
        assert_eq!(adler32(b"Wikipedia"), 0x11E6_0398);
    }

    #[test]
    fn builds_icon_resource_for_the_linker() {
        let res = icon_res(&[(16, vec![1, 2, 3]), (256, vec![4, 5, 6, 7])]);
        // Leerer Kopf-Eintrag, mit dem jede .res-Datei beginnt
        assert_eq!(&res[..8], &[0, 0, 0, 0, 0x20, 0, 0, 0]);
        assert_eq!(&res[8..16], &[0xFF, 0xFF, 0, 0, 0xFF, 0xFF, 0, 0]);
        assert_eq!(res.len() % 4, 0, "Einträge sind auf 4 Byte ausgerichtet");
        // Gruppe: reserviert 0, Typ 1 (Symbol), 2 Bilder; 256 px wird als 0 eingetragen
        let group = [0u8, 0, 1, 0, 2, 0];
        let at = res.windows(6).position(|w| w == group).expect("Symbolgruppe vorhanden");
        assert_eq!(res[at + 6], 16);
        assert_eq!(res[at + 6 + 14], 0);
    }

    #[test]
    fn builds_manifest_resource() {
        let res = manifest_res();
        assert_eq!(res.len() % 4, 0);
        let u16_at = |i: usize| u16::from_le_bytes(res[i..i + 2].try_into().unwrap());
        let data_len = u32::from_le_bytes(res[0..4].try_into().unwrap()) as usize;
        assert_eq!(u16_at(10), RT_MANIFEST);
        assert_eq!(u16_at(14), 1, "Ressourcen-ID 1 = Manifest des Programms");
        let xml = std::str::from_utf8(&res[32..32 + data_len]).expect("UTF-8");
        assert!(xml.starts_with("<?xml"));
        // Läuft ohne erhöhte Rechte; die Rechte kommen nur über die UAC-Abfrage (sys::run_as_admin).
        assert!(xml.contains(r#"level="asInvoker""#));
        assert!(xml.contains("8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a"), "Windows 10/11");
        assert!(xml.contains("longPathAware"));
        assert!(xml.trim_end().ends_with("</assembly>"));
    }
}
