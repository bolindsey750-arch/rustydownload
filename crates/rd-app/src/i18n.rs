use serde::Deserialize;
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::sync::OnceLock;

#[derive(Deserialize)]
struct Table {
    keys: Vec<String>,
    langs: BTreeMap<String, (String, Vec<String>)>,
}

fn table() -> &'static Table {
    static T: OnceLock<Table> = OnceLock::new();
    T.get_or_init(|| serde_json::from_str(include_str!("../locales/strings.json")).expect("valid locale table"))
}

thread_local! {
    static CURRENT: RefCell<HashMap<&'static str, &'static str>> = RefCell::new(HashMap::new());
}

pub fn languages() -> Vec<(&'static str, &'static str)> {
    let mut v: Vec<_> = table().langs.iter().map(|(k, (n, _))| (k.as_str(), n.as_str())).collect();
    v.sort_by_key(|(k, n)| (*k != "en", *n));
    v
}

pub fn set(lang: &str) {
    let t = table();
    let map = t.langs.get(lang).map(|(_, vals)| t.keys.iter().map(String::as_str).zip(vals.iter().map(String::as_str)).collect()).unwrap_or_default();
    CURRENT.with(|c| *c.borrow_mut() = map);
}

pub fn tr(s: &'static str) -> &'static str {
    CURRENT.with(|c| c.borrow().get(s).copied().unwrap_or(s))
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_language_is_complete() {
        let t = super::table();
        assert_eq!(t.langs.len(), 24);
        for (k, (_, v)) in &t.langs {
            assert!(k == "en" || v.len() == t.keys.len(), "{k}");
        }
    }
}
