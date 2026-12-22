//! The pak builder of Bloody Roar 1, 2 and 3: the games' logic (`game/`, one for all three, built into
//! `logic/bloody_roar.wasm`) and the player's own discs, as the three converters read them, become one pak a game.
//! Bloody Roar plays on Bloody Roar 2's engine and files, so its pak holds both discs.

mod image;
mod sectors;

use anyhow::{bail, ensure, Context, Result};
use ok_pak_common::builder::{Files, Game, Input, Job, Kind, Out, Pak, PakBuilder, Sources, Vfs};
use sectors::{br1, br3};

const LOGIC: &[u8] = include_bytes!("../logic/bloody_roar.wasm");
const CHOOSE: &str = "Choose its .cue with the .bin files beside it, or a .bin, .iso, .chd, .zip or .7z file.";

const DISC_1: Input =
    Input { id: "br1", name: "Bloody Roar", about: "PlayStation, USA (SCUS-94199). Four fighters and eleven stages.", choose: CHOOSE, required: true, kind: Kind::Image, optional: &[] };
const DISC_2: Input = Input { id: "br2", name: "Bloody Roar 2", about: "PlayStation, USA (SCUS-94424).", ..DISC_1 };
const DISC_3: Input = Input { id: "br3", name: "Bloody Roar 3", about: "PlayStation 2, USA (SLUS-20212) or Europe (SLES-50203). Local multiplayer.", ..DISC_1 };
const QUAKE: Input =
    Input { id: "q3", name: "Quake III Arena", about: "Two of its maps become stages. Optional.", choose: "Choose pak0.pk3 in its baseq3 folder.", required: false, kind: Kind::Image, optional: &[] };
const GAMES: [Game; 3] = [
    Game { id: "br1", name: "Bloody Roar", stage: Some("ALPHA"), inputs: &[DISC_1, DISC_2, QUAKE] },
    Game {
        id: "br2",
        name: "Bloody Roar 2",
        stage: Some("ALPHA"),
        inputs: &[DISC_2, Input { required: false, about: "PlayStation, USA (SCUS-94199). Its fighters and stages join. Optional.", ..DISC_1 }, QUAKE],
    },
    Game { id: "br3", name: "Bloody Roar 3", stage: Some("ALPHA"), inputs: &[DISC_3] },
];

fn manifest(game: &str) -> Result<&'static str> {
    Ok(match game {
        "br1" => include_str!("../logic/br1.json"),
        "br2" => include_str!("../logic/br2.json"),
        "br3" => include_str!("../logic/br3.json"),
        _ => bail!("no game {game}"),
    })
}

/// A converter's files, in a folder of the pak ("" or ending with "/").
struct Folder<'a>(&'a dyn Vfs, &'static str);

impl Folder<'_> {
    fn add(&self, path: &str, data: &[u8]) -> Result<(), String> {
        self.0.write(&format!("{}{path}", self.1), data).map_err(|e| format!("{e:#}"))
    }
}
macro_rules! sinks {
    ($($sink:path),*) => {$(
        impl $sink for Folder<'_> {
            fn put(&mut self, path: &str, data: &[u8]) -> Result<(), String> {
                self.add(path, data)
            }
        }
    )*};
}
sinks!(br1::Sink, ok_br2_converter::Sink, br3::Sink, ok_q3_converter::runtime::Sink);

/// The image of the disc `id`, None where the player gave none.
fn disc(from: &Sources, job: &Job, id: &str) -> Result<Option<Box<dyn ok_br2_converter::SectorReader>>> {
    let Some(source) = from.get(id) else { return Ok(None) };
    let Files::Image { folder, name } = &source.files else { bail!("choose a disc image, not a folder") };
    // (only the first game reads its music from audio tracks)
    image::open(folder.as_ref(), name, id == "br1", job.scratch, job.log).map(Some)
}

/// The `.pk3` files with the chosen one.
fn quake(from: &Sources) -> Result<Option<ok_q3_converter::runtime::Converter>> {
    use ok_q3_converter::{runtime, vfs::ReadSeek};
    let Some(source) = from.get(QUAKE.id) else { return Ok(None) };
    let Files::Image { folder, .. } = &source.files else { bail!("choose pak0.pk3, not its folder") };
    let mut paks: Vec<(String, Box<dyn ReadSeek>)> = Vec::new();
    for (name, _) in folder.files() {
        if name.to_ascii_lowercase().ends_with(".pk3") {
            let file = folder.file(&name).with_context(|| format!("Missing {name}"))?.open()?;
            paks.push((name, Box::new(file)));
        }
    }
    ensure!(!paks.is_empty(), "choose pak0.pk3 in Quake III Arena's baseq3 folder");
    Ok(Some(runtime::Converter::new(runtime::Paks::open(paks)?)))
}

pub struct BloodyRoar;

impl PakBuilder for BloodyRoar {
    fn games(&self) -> &'static [Game] {
        &GAMES
    }
    fn build(&self, game: &str, from: &Sources, job: &Job, out: &mut dyn Out) -> Result<()> {
        let manifest = manifest(game)?;
        let step = |id: &str, done: usize, total: usize, step: &str| {
            (job.log)(&format!("[{id} {done}/{total}] {step}"));
            !(job.cancelled)()
        };
        // (every disc is checked before anything is converted)
        let one = disc(from, job, "br1")?.map(br1::open).transpose()?;
        let two = disc(from, job, "br2")?;
        if let Some(two) = &two {
            ensure!(two.raw(), "an ISO image of Bloody Roar 2 holds no music: use the .bin with its .cue, or a .chd");
        }
        let two = two.map(ok_br2_converter::Disc::open).transpose()?;
        let three = disc(from, job, "br3")?.map(br3::open).transpose()?;
        let maps = quake(from)?;
        let pak = Pak::new(manifest, LOGIC, job, out)?;
        let made = (|| -> Result<()> {
            if let Some(maps) = maps {
                maps.run(&mut Folder(&pak, "q3/"), &mut |p| step("q3", p.done, p.total, &p.step))?;
            }
            if let Some(disc) = one {
                br1::Converter::new(disc).run(&mut Folder(&pak, "br1/"), &mut |p| step("br1", p.done, p.total, &p.step))?;
            }
            if let Some(disc) = two {
                let options = ok_br2_converter::Options { viewer: false, threads: job.jobs.clamp(1, 8) };
                ok_br2_converter::Converter::new(disc, options).run(&mut Folder(&pak, ""), &mut |p| step("br2", p.done, p.total, &p.step))?;
            }
            if let Some(disc) = three {
                br3::Converter::new(disc)?.run(&mut Folder(&pak, ""), &mut |p| step("br3", p.done, p.total, &p.step))?;
            }
            Ok(())
        })();
        // (a stopped converter has its own words for it)
        job.go()?;
        made?;
        ensure!(pak.exists("manifest.json"), "the {game} disc is missing");
        pak.finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_logic_and_each_manifest_make_a_pak_of_the_game() {
        for game in GAMES {
            let file = std::env::temp_dir().join(format!("ok_{}_{}.pak", game.id, std::process::id()));
            let manifest: kumite_pak::Manifest = serde_json::from_str(manifest(game.id).unwrap()).unwrap();
            let pak = kumite_pak::Writer::new(std::fs::File::create(&file).unwrap(), &manifest, LOGIC).unwrap();
            pak.finish().unwrap();
            let made = kumite_pak::Pak::open(std::fs::File::open(&file).unwrap()).unwrap();
            std::fs::remove_file(&file).unwrap();
            assert_eq!(made.manifest().id, game.id);
        }
        assert!(manifest("br4").is_err());
    }
}
