//! A disc image as the converters read it: random-access sectors, with the audio tracks of a cue sheet.

use anyhow::{ensure, Context, Result};
use ok_br2_converter::{ReadAt, SectorReader};
use ok_converter_common::disc::{is_archive, main_image, unpack, Disc, Folder};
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

/// [`open_tracks`]; with `audio`, a track chosen without its cue sheet is opened by the sheet beside it.
fn open_image(folder: &dyn Folder, name: &str, audio: bool, log: &(dyn Fn(&str) + Sync)) -> Result<Box<dyn SectorReader>> {
    if !audio {
        return open_tracks(folder, name, audio);
    }
    let sheet = Disc::open(folder, name).ok().filter(|d| d.format == "cue").map(|d| d.image);
    let image = open_tracks(folder, sheet.as_deref().unwrap_or(name), audio)?;
    if image.audio_tracks().is_empty() {
        log("No music found on this disc image: for the music, choose the .cue with all its .bin files, or a .chd");
    }
    Ok(image)
}

/// The image `name` among `folder`'s files, or the one in the archive `name`. `audio`: with every track of its cue sheet.
pub fn open(folder: &dyn Folder, name: &str, audio: bool, scratch: impl FnOnce() -> Result<Arc<dyn Store>>, log: &(dyn Fn(&str) + Sync)) -> Result<Box<dyn SectorReader>> {
    if !is_archive(name) {
        return open_image(folder, name, audio, log);
    }
    let archive = folder.file(name).with_context(|| format!("Missing {name}"))?;
    let unpacked = unpack(archive.as_ref(), scratch()?, log)?;
    let image = main_image(&unpacked).with_context(|| format!("No disc image in {name}"))?;
    open_image(&unpacked, &image, audio, log)
}

#[test]
fn a_cue_sheet_names_only_files_beside_it() {
    assert!(beside("Track 01.bin"));
    for name in ["../card", "/etc", "a/b", "C:x", "a\\b", "", ".."] {
        assert!(!beside(name), "{name}");
    }
}

#[test]
#[allow(clippy::unwrap_used)]
fn a_track_brings_its_sheet_and_the_music() {
    use ok_converter_common::disc::StdFolder;
    let dir = std::env::temp_dir().join(format!("bloody_roar_image_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut data = vec![0u8; 2352 * 20];
    data[..12].copy_from_slice(&[0, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 0]);
    std::fs::write(dir.join("G (Track 1).bin"), data).unwrap();
    std::fs::write(dir.join("G (Track 2).bin"), vec![1u8; 2352 * 5]).unwrap();
    let cue = "FILE \"G (Track 1).bin\" BINARY\n TRACK 01 MODE2/2352\n INDEX 01 00:00:00\nFILE \"G (Track 2).bin\" BINARY\n TRACK 02 AUDIO\n INDEX 00 00:00:00\n INDEX 01 00:00:02\n";
    let said = std::sync::Mutex::new(0);
    let tracks = |name: &str| {
        let log = |_: &str| *said.lock().unwrap() += 1;
        let image = open(&StdFolder(dir.clone()), name, true, || anyhow::bail!("no archive"), &log).unwrap();
        assert_eq!(image.sectors(), 20);
        image.audio_tracks().iter().map(|t| (t.number, t.sectors)).collect::<Vec<_>>()
    };
    // without a sheet: the game still converts, and says what is not there
    assert_eq!((tracks("G (Track 1).bin"), *said.lock().unwrap()), (vec![], 1));
    std::fs::write(dir.join("G.cue"), cue).unwrap();
    for name in ["G.cue", "G (Track 1).bin", "G (Track 2).bin"] {
        assert_eq!((tracks(name), *said.lock().unwrap()), (vec![(2, 3)], 1), "{name}");
    }
    std::fs::remove_file(dir.join("G (Track 2).bin")).unwrap();
    assert_eq!((tracks("G (Track 1).bin"), *said.lock().unwrap()), (vec![], 2));
    std::fs::remove_dir_all(&dir).unwrap();
}
