//! What the games saved before they were paks: natively in the folder `beast`, in a browser under names of their own.
use ok_pak_common::builder::{OldSave, Saves};
use std::collections::BTreeMap;

const CARD_FOLDER: &str = "beast/br3/memcard/";

pub fn of(game: &str, kept: &dyn Saves) -> Vec<OldSave> {
    if game == "br3" {
        return vec![OldSave { read: |kept, file| card(kept).or_else(|| kept.read(file)), ..OldSave::new("card", "openkumite_br3_card") }];
    }
    // (the first two games shared all they saved; `br2_` is from the first browser builds)
    let own = [("card", "save"), ("prefs", "prefs"), ("net", "net")].map(|(name, file)| OldSave {
        read: |kept, file| kept.read(&format!("beast/{file}.json")).or_else(|| kept.read(&format!("okb_{file}"))).or_else(|| kept.read(&format!("br2_{file}"))),
        ..OldSave::new(name, file)
    });
    let folder = kept.list("beast/replays/").into_iter().filter(|f| f.ends_with(".okbr") || f.ends_with(".br2r"));
    let folder = folder.map(|f| OldSave::new(&replay(&f), &f).listed());
    // (a browser keeps text only)
    let page = kept.list("br2r/").into_iter().filter(|f| f.contains('.'));
    let page = page.map(|f| OldSave { read: |kept, file| base64(&kept.read(file)?), ..OldSave::new(&replay(&f), &f).listed() });
    own.into_iter().chain(folder).chain(page).collect()
}

/// A replay file's name as the games' logic has it (its `save_name`).
fn replay(file: &str) -> String {
    let name = file.rsplit('/').next().unwrap_or_default();
    let stem = name.rsplit_once('.').map_or(name, |(stem, _)| stem);
    let plain = stem.bytes().filter(u8::is_ascii_alphanumeric).map(|c| char::from(c.to_ascii_lowercase()));
    "r_".chars().chain(plain).take(32).collect()
}

/// The third game's memory card, a folder, as its logic keeps it: files and folders (None) by path.
fn card(kept: &dyn Saves) -> Option<Vec<u8>> {
    let mut nodes = BTreeMap::new();
    let mut folders = vec![CARD_FOLDER.to_owned()];
    while let Some(folder) = folders.pop() {
        for path in kept.list(&folder) {
            let name = path.strip_prefix(CARD_FOLDER)?.trim_end_matches('/').to_owned();
            if path.ends_with('/') {
                nodes.insert(name, None);
                folders.push(path);
            } else {
                nodes.insert(name, Some(kept.read(&path)?));
            }
        }
    }
    (!nodes.is_empty()).then(|| serde_json::to_vec(&serde_json::json!({ "nodes": nodes })).ok()).flatten()
}

fn base64(text: &[u8]) -> Option<Vec<u8>> {
    let (mut out, mut bits, mut n) = (Vec::new(), 0u32, 0);
    for c in text.iter().filter(|c| **c != b'=') {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        };
        (bits, n) = (bits << 6 | u32::from(v), n + 6);
        if n >= 8 {
            n -= 8;
            out.push((bits >> n) as u8);
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use bloody_roar_pak::fight::br3::memcard::{CardStore, MemoryCard};

    struct Kept(Vec<(&'static str, &'static [u8])>);
    impl Saves for Kept {
        fn read(&self, file: &str) -> Option<Vec<u8>> {
            self.0.iter().find(|f| f.0 == file && !file.ends_with('/')).map(|f| f.1.to_vec())
        }
        fn list(&self, start: &str) -> Vec<String> {
            let one = |f: &&(&str, _)| f.0.strip_prefix(start).is_some_and(|r| !r.is_empty() && !r.trim_end_matches('/').contains('/'));
            self.0.iter().filter(one).map(|f| f.0.to_owned()).collect()
        }
    }
    fn read(game: &str, kept: &Kept, name: &str) -> Option<Vec<u8>> {
        of(game, kept).iter().filter(|s| s.name == name).find_map(|s| (s.read)(kept, &s.file))
    }

    #[test]
    fn the_folder_from_before_the_paks_is_read() {
        let kept = Kept(vec![
            ("beast/save.json", b"card"),
            ("beast/prefs.json", b"{}"),
            ("beast/replays/20260102-030405_YUG-ALI.okbr", b"new"),
            ("beast/replays/old.br2r", b"old"),
            ("beast/replays/note.txt", b"-"),
            ("beast/br3/memcard/BASLUS-1/", b""),
            ("beast/br3/memcard/BASLUS-1/empty/", b""),
            ("beast/br3/memcard/BASLUS-1/icon.sys", &[0, 255]),
        ]);
        for game in ["br1", "br2"] {
            assert_eq!((read(game, &kept, "card").unwrap(), read(game, &kept, "prefs").unwrap(), read(game, &kept, "net")), (b"card".to_vec(), b"{}".to_vec(), None));
            let replays: Vec<_> = of(game, &kept).into_iter().filter(|s| s.listed).map(|s| s.name).collect();
            assert_eq!(replays, ["r_20260102030405yugali", "r_old"]);
            assert_eq!(read(game, &kept, "r_20260102030405yugali").unwrap(), b"new");
        }
        let card: MemoryCard = serde_json::from_slice(&read("br3", &kept, "card").unwrap()).unwrap();
        assert_eq!(card.read("BASLUS-1/icon.sys").unwrap(), [0, 255]);
        assert_eq!(card.list("BASLUS-1").unwrap().len(), 2);
    }

    #[test]
    fn a_browsers_storage_is_read() {
        let kept = Kept(vec![("br2_save", b"card"), ("br2r/One.okbr", b"AP8B"), ("openkumite_br3_card", b"{}")]);
        assert_eq!(read("br1", &kept, "card").unwrap(), b"card");
        assert_eq!(read("br2", &kept, "r_one").unwrap(), [0, 255, 1]);
        assert_eq!(read("br3", &kept, "card").unwrap(), b"{}");
        assert_eq!(base64(b"AA=="), Some(vec![0]));
        assert!(of("br3", &Kept(vec![])).iter().all(|s| (s.read)(&Kept(vec![]), &s.file).is_none()));
    }
}
