//! A disc image as the converters read it: random-access sectors, with the audio tracks of a cue sheet.

use anyhow::{ensure, Context, Result};
use ok_br2_converter::{ReadAt, SectorReader};
use ok_converter_common::disc::{is_archive, main_image, unpack, Folder};
use ok_converter_common::io::{ReadSeek, Store};
use std::io::{Read, Seek, SeekFrom};
use std::sync::Arc;

struct Input(Box<dyn ReadSeek>, u64);

impl ReadAt for Input {
    fn read_at(&mut self, offset: u64, data: &mut [u8]) -> std::io::Result<()> {
        self.0.seek(SeekFrom::Start(offset))?;
        self.0.read_exact(data)
    }
    fn len(&self) -> u64 {
        self.1
    }
}

fn input(mut f: Box<dyn ReadSeek>) -> std::io::Result<Box<dyn ReadAt>> {
    let len = f.seek(SeekFrom::End(0))?;
    Ok(Box::new(Input(f, len)))
}

/// A name in a cue sheet is a file beside it, never a path.
fn beside(name: &str) -> bool {
    !name.contains(['/', '\\', ':', '\0']) && !matches!(name, "" | "." | "..")
}

/// Read tracks next to the selected cue only. A worker supplies the same interface over its picked File objects.
fn open_tracks(folder: &dyn Folder, name: &str, audio: bool) -> Result<Box<dyn SectorReader>> {
    let open = |n: &str| {
        let file = folder.file(n).or_else(|| folder.files().iter().find(|(key, _)| key.eq_ignore_ascii_case(n)).and_then(|(key, _)| folder.file(key)));
        file.ok_or_else(|| anyhow::anyhow!("Select {n} together with the cue sheet"))?.open()
    };
    let file = open(name)?;
    let image: Box<dyn SectorReader> = if name.to_ascii_lowercase().ends_with(".cue") {
        let mut cue = String::new();
        file.take(65537).read_to_string(&mut cue)?;
        ensure!(cue.len() <= 65536, "The cue sheet is too large");
        let mut track = |n: &str| {
            if !beside(n) {
                return Err(std::io::Error::other("Invalid track name"));
            }
            input(open(n).map_err(std::io::Error::other)?)
        };
        if audio {
            Box::new(ok_br2_converter::open_cue_all(&cue, &mut track)?)
        } else {
            ok_br2_converter::open_cue(&cue, &mut track)?
        }
    } else {
        ok_br2_converter::open_read_at(input(file)?)?
    };
    Ok(image)
}

/// The image `name` among `folder`'s files, or the one in the archive `name`. `audio`: with every track of its cue sheet.
pub fn open(folder: &dyn Folder, name: &str, audio: bool, scratch: impl FnOnce() -> Result<Arc<dyn Store>>, log: &(dyn Fn(&str) + Sync)) -> Result<Box<dyn SectorReader>> {
    if !is_archive(name) {
        return open_tracks(folder, name, audio);
    }
    let archive = folder.file(name).with_context(|| format!("Missing {name}"))?;
    let unpacked = unpack(archive.as_ref(), scratch()?, log)?;
    let image = main_image(&unpacked).with_context(|| format!("No disc image in {name}"))?;
    open_tracks(&unpacked, &image, audio)
}

#[test]
fn a_cue_sheet_names_only_files_beside_it() {
    assert!(beside("Track 01.bin"));
    for name in ["../card", "/etc", "a/b", "C:x", "a\\b", "", ".."] {
        assert!(!beside(name), "{name}");
    }
}
