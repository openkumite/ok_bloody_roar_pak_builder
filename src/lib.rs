//! The pak builder of Bloody Roar 1, 2 and 3: the games' logic (`game/`, one for all three, built into
//! `logic/bloody_roar.wasm`) and the player's own discs, as the three converters read them, become one pak a game.
//! Bloody Roar plays on Bloody Roar 2's engine and files, so its pak holds both discs.

mod image;
mod old_saves;
mod sectors;

use anyhow::{bail, ensure, Context, Result};
use ok_pak_common::builder::{Files, Game, Input, InputKind, Job, OldSave, Out, Pak, PakBuilder, Saves, Sources, Vfs};
use sectors::{br1, br3};

const LOGIC: &[u8] = include_bytes!("../logic/bloody_roar.wasm");
const CHOOSE: &str = "Choose its .cue with the .bin files beside it, or a .bin, .iso, .chd, .zip or .7z file.";

pub const DISC_1: Input = Input {
    id: "br1",
    name: "Bloody Roar",
    about: "PlayStation, USA (SCUS-94199). Four fighters and eleven stages.",
    choose: CHOOSE,
    required: true,
    kind: InputKind::Image,
    types: &[],
    bytes: 450_000_000,
    optional: &[],
};
pub const DISC_2: Input = Input { id: "br2", name: "Bloody Roar 2", about: "PlayStation, USA (SCUS-94424).", bytes: 550_000_000, ..DISC_1 };
pub const DISC_3: Input = Input { id: "br3", name: "Bloody Roar 3", about: "PlayStation 2, USA (SLUS-20212) or Europe (SLES-50203). Local multiplayer.", bytes: 850_000_000, ..DISC_1 };
const QUAKE: Input = Input {
    id: "q3",
    name: "Quake III Arena",
    about: "Two of its maps become stages. Optional.",
    choose: "Choose pak0.pk3 in its baseq3 folder.",
    required: false,
    kind: InputKind::Image,
    types: &["pk3"],
    bytes: 10_000_000,
    optional: &[],
};
/// The games' version is the builder's: OpenKumite offers a pak its new logic only when they differ.
const VERSION: &str = env!("CARGO_PKG_VERSION");
const GAMES: [Game; 3] = [
    Game { id: "br1", name: "Bloody Roar", version: VERSION, data: 0, stage: Some("ALPHA"), inputs: &[DISC_1, DISC_2, QUAKE] },
    Game {
        id: "br2",
        name: "Bloody Roar 2",
        version: VERSION,
        data: 0,
        stage: Some("ALPHA"),
        inputs: &[DISC_2, Input { required: false, about: "PlayStation, USA (SCUS-94199). Its fighters and stages join. Optional.", ..DISC_1 }, QUAKE],
    },
    Game { id: "br3", name: "Bloody Roar 3", version: VERSION, data: 0, stage: Some("ALPHA"), inputs: &[DISC_3] },
];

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

/// The player's copies, each opened and found to be the right one.
pub struct Discs {
    one: Option<br1::Disc>,
    two: Option<ok_br2_converter::Disc>,
    three: Option<br3::Disc>,
    maps: Option<ok_q3_converter::runtime::Converter>,
}

impl Discs {
    pub fn open(from: &Sources, job: &Job) -> Result<Self> {
        let two = disc(from, job, "br2")?;
        if let Some(two) = &two {
            ensure!(two.raw(), "an ISO image of Bloody Roar 2 holds no music: use the .bin with its .cue, or a .chd");
        }
        Ok(Self {
            one: disc(from, job, "br1")?.map(br1::open).transpose()?,
            two: two.map(ok_br2_converter::Disc::open).transpose()?,
            three: disc(from, job, "br3")?.map(br3::open).transpose()?,
            maps: quake(from)?,
        })
    }
    /// Convert them into `to`, each into the folder `at` its id ("" or ending with "/").
    pub fn convert(self, job: &Job, to: &dyn Vfs, at: &dyn Fn(&str) -> &'static str) -> Result<()> {
        let step = |id: &str, done: usize, total: usize, step: &str| {
            (job.log)(&format!("[{id} {done}/{total}] {step}"));
            !(job.cancelled)()
        };
        let made = (|| -> Result<()> {
            if let Some(maps) = self.maps {
                maps.run(&mut Folder(to, at("q3")), &mut |p| step("q3", p.done, p.total, &p.step))?;
            }
            if let Some(disc) = self.one {
                br1::Converter::new(disc).run(&mut Folder(to, at("br1")), &mut |p| step("br1", p.done, p.total, &p.step))?;
            }
            if let Some(disc) = self.two {
                let options = ok_br2_converter::Options { viewer: false, threads: job.jobs.clamp(1, 8) };
                ok_br2_converter::Converter::new(disc, options).run(&mut Folder(to, at("br2")), &mut |p| step("br2", p.done, p.total, &p.step))?;
            }
            if let Some(disc) = self.three {
                br3::Converter::new(disc)?.run(&mut Folder(to, at("br3")), &mut |p| step("br3", p.done, p.total, &p.step))?;
            }
            Ok(())
        })();
        // (a stopped converter has its own words for it)
        job.go()?;
        made
    }
}

pub struct BloodyRoar;

impl PakBuilder for BloodyRoar {
    fn games(&self) -> &'static [Game] {
        &GAMES
    }
    fn logic(&self) -> &'static [u8] {
        LOGIC
    }
    fn build(&self, game: &str, from: &Sources, job: &Job, out: &mut dyn Out) -> Result<()> {
        let made = ok_pak_common::builder::game(&GAMES, game)?;
        // (every disc is checked before anything is converted)
        let discs = Discs::open(from, job)?;
        let pak = Pak::new(made, LOGIC, job, out)?;
        discs.convert(job, &pak, &|id| match id {
            "q3" => "q3/",
            "br1" => "br1/",
            _ => "",
        })?;
        ensure!(pak.exists("manifest.json"), "the {game} disc is missing");
        pak.finish()
    }
    fn old_saves(&self, game: &str, kept: &dyn Saves) -> Vec<OldSave> {
        old_saves::of(game, kept)
    }
}
