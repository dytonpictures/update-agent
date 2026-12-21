//! Versionen vergleichen – gemeinsam für Windows und Linux (Paketlisten, Selbst-Update).

use std::cmp::Ordering;

/// Vergleicht Versionsnummern teilweise numerisch ("1.10" > "1.9").
pub fn compare_versions(a: &str, b: &str) -> Ordering {
    let parts = |s: &str| -> Vec<String> {
        s.split(|c: char| !c.is_ascii_alphanumeric())
            .filter(|p| !p.is_empty())
            .map(str::to_lowercase)
            .collect()
    };
    let (pa, pb) = (parts(a), parts(b));
    for i in 0..pa.len().max(pb.len()) {
        let x = pa.get(i).map_or("0", String::as_str);
        let y = pb.get(i).map_or("0", String::as_str);
        let o = match (x.parse::<u64>(), y.parse::<u64>()) {
            (Ok(m), Ok(n)) => m.cmp(&n),
            _ => x.cmp(y),
        };
        if o != Ordering::Equal {
            return o;
        }
    }
    Ordering::Equal
}

/// Ist `candidate` neuer als `current`? Ein Zusatz (`0.4.0-beta`) ist eine Vorabversion und
/// damit ÄLTER als dieselbe Nummer ohne Zusatz (wie bei SemVer).
pub fn is_newer(candidate: &str, current: &str) -> bool {
    let split = |v: &str| -> (String, Option<String>) {
        match v.split_once('-') {
            Some((n, s)) => (n.to_string(), Some(s.to_string())),
            None => (v.to_string(), None),
        }
    };
    let ((cn, cs), (un, us)) = (split(candidate), split(current));
    match compare_versions(&cn, &un) {
        Ordering::Equal => match (cs, us) {
            (None, Some(_)) => true,
            (Some(a), Some(b)) => compare_versions(&a, &b) == Ordering::Greater,
            _ => false,
        },
        ord => ord == Ordering::Greater,
    }
}
