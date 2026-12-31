//! The PS2 game's ported front end on screen (engine addition): the frame's draw list of `fight::br3` (`Draw2d`) as
//! the engine's 2D quads, its textures decoded from the sets' `.ti` files once and kept.
//!
//! State: presentation (reads the state, never writes it; its texture cache is the GPU's copy)
//!
//! The GS's coordinates of a draw become the 640 × 224 field the game shows (x − 0x6c0; y − 0x790 for a halved
//! primitive, y − 0x720 otherwise), the field fitted to the window at 4:3 (each field line two of the frame's), the
//! colour divided by 0x80 (the GS's 1.0); drawn back to front by depth (the game's depth test).
//!
//! The frame's models (`Draw3d`) go through the PS2 model pipeline: each model part made once into a mesh whose
//! vertices are skinned to the game's matrix they use (one joint each), the game's live matrices its joint palette
//! every frame, the game's view × projection (to the GS's screen) turned into the window's clip space over the same
//! 4:3 picture as the 2D (its depth from the projection's Z range, the near end first).

use crate::fight::br3::draw::TexRef;
use crate::fight::br3::model::Tri3;
use crate::fight::br3::Machine;
use crate::formats::br3_ti;
use crate::formats::gltf_model::{Image, Vertex};
use crate::formats::palette_model::{Blend, Draw, PaletteModel, MAX_PALETTE};
use crate::render::ps2::{Ps2Instance, Ps2Light, Ps2Model, Ps2Texture, Quad2, QuadBlend, Rect};
use crate::render::ConsolePass;
use glam::Mat4;
use std::collections::HashMap;

/// The field the game draws (the display's 224 lines of 640).
const FIELD: [f32; 2] = [640.0, 224.0];

/// In a part's blend: only its partly see-through triangles, drawn after every model's solid ones (they hide what is
/// drawn behind them later: a hole in the picture).
const VEIL: u32 = 0x200;

/// A model's part on the GPU: (model, part, blend, its set's texture table).
type PartKey = (u32, u32, u32, u32);

/// What the GPU's copy of a part was made from: its table's version (`Machine::ti_versions`) and the model's parts
/// (their address and count).
type PartOf = (u32, u32, u32);

/// What one frame decoded for the parts it made.
#[derive(Default)]
struct Decoded {
    /// by model: its triangles by part
    tris: HashMap<u32, Vec<Vec<Tri3>>>,
    /// by texture table and image
    images: HashMap<(u32, u32), Option<Image>>,
}

#[derive(Default)]
pub struct FrontView {
    /// (with its own alpha or solid) with the version of its table (`Machine::ti_versions`)
    textures: HashMap<(TexRef, bool), (u32, Option<(Ps2Texture, [f32; 2])>)>,
    /// the machine's `textures_generation` the cache holds
    generation: u32,
    /// the models' parts on the GPU, made once (None: nothing to draw), by model, part, blend (the low byte 0 opaque or, where its texels say so, see-through, 1 added, 2 blended, 3 taken
    /// away; `VEIL`; 0x100 with FIX << 16 when the alpha is the form's FIX) and texture table,
    /// with the game's matrices the part's palette takes, in its joints' order (a part's own palette: a model can have
    /// more matrices than the GPU's palette holds, `MAX_PALETTE`)
    parts: HashMap<PartKey, (PartOf, Option<(Ps2Model, Vec<u32>)>)>,
    /// the frame's instances (one per part drawn), kept from frame to frame
    instances: Vec<Ps2Instance>,
    /// the engine takes the quads' depths and the see-through draws (an older one does neither; None: not asked yet)
    depths: Option<bool>,
    /// the engine takes a part's alpha with its instance (the one that draws a shadow's parts once does)
    fixed: Option<bool>,
    /// the movie showing (`fight::br3::movie`): its file, its decoder, the picture shown and its texture
    movie: Option<MovieView>,
}

/// A movie's pictures as the presentation decodes them (`formats::pss`): on demand, up to the one the game's movie
/// state shows.
struct MovieView {
    bytes: std::sync::Arc<[u8]>,
    decoder: crate::formats::pss::Movie,
    /// the pictures decoded so far
    decoded: u32,
    texture: Option<Ps2Texture>,
}

/// A colour of the GS's (1.0 = full): with a texture it is what the texels are multiplied by, 0x80 = 1.0; without one it
/// is the pixel's own, 0xff = 1.0. The alpha is the blend's either way, 0x80 = 1.0.
fn gs_colour(c: [u8; 4], textured: bool) -> [f32; 4] {
    let one = if textured { 128.0 } else { 255.0 };
    [c[0] as f32 / one, c[1] as f32 / one, c[2] as f32 / one, c[3] as f32 / 128.0]
}

/// A texture whose own alpha does not count (the GS's TCC off): its black texels, 0 in it, are no holes.
fn solid(rgba: &mut [u8]) {
    rgba.iter_mut().skip(3).step_by(4).for_each(|a| *a = 255);
}

impl FrontView {
    /// The window's 4:3 picture, the game's 640 x 448 filling it as on a TV: its top left and its scale (window pixels
    /// per field pixel, x and y).
    fn fit(win: [f32; 2]) -> ([f32; 2], [f32; 2]) {
        let k = (win[0] / 640.0).min(win[1] / 480.0);
        let (w, h) = (640.0 * k, 480.0 * k);
        ([(win[0] - w) / 2.0, (win[1] - h) / 2.0], [w / FIELD[0], h / FIELD[1]])
    }

    /// The quads' texture `t`, `opaque` where its own alpha does not count (the blend's FIX, or TCC off).
    fn texture(&mut self, r: &mut ConsolePass, m: &Machine, (t, opaque): (TexRef, bool)) -> Option<usize> {
        let version = m.ti_versions.get(&t.table).copied().unwrap_or(0);
        if self.textures.get(&(t, opaque)).is_none_or(|e| e.0 != version) {
            let made = m.ti_copies.get(&t.table).and_then(|bytes| br3_ti::decode(bytes, t.image as usize));
            let made = made.map(|mut im| {
                if opaque {
                    solid(&mut im.rgba);
                }
                (r.ps2_texture(im.width, im.height, &im.rgba, false), [im.width as f32, im.height as f32])
            });
            self.textures.insert((t, opaque), (version, made));
        }
        self.textures.get(&(t, opaque))?.1.as_ref().map(|_| 0)
    }

    /// A model's part as a mesh: its triangles (from the RAM) with their textures decoded, a joint per vertex (the
    /// game's matrix it uses), the PS2's modulation (0x80 = 1.0) in the vertex colour; draws by texture, unlit, alpha
    /// tested, the partly see-through ones blended (`over`: the engine can).
    fn part_mesh(m: &Machine, decoded: &mut Decoded, (model, part, blend, table): PartKey, set: u32, over: bool) -> Option<(PaletteModel, Vec<u32>)> {
        let parts = decoded.tris.entry(model).or_insert_with(|| {
            let mut parts = Vec::new();
            for t in m.model_triangles(model) {
                let p = t.part as usize;
                if parts.len() <= p {
                    parts.resize_with(p + 1, Vec::new);
                }
                parts[p].push(t);
            }
            parts
        });
        let tris = parts.get(part as usize).filter(|t| !t.is_empty())?;
        let veiled = blend & VEIL != 0;
        let mut images: Vec<Image> = Vec::new();
        let mut image_of: HashMap<(u32, bool), Option<usize>> = HashMap::new();
        let mut by_image: HashMap<Option<usize>, Vec<u32>> = HashMap::new();
        // the triangles partly see-through, by runs of one image: drawn after the others, in the game's order
        let mut veils: Vec<(Option<usize>, Vec<u32>)> = Vec::new();
        let mut partly: HashMap<usize, bool> = HashMap::new();
        let mut vertices = Vec::with_capacity(tris.len() * 3);
        // the part's own palette: each game matrix it uses, numbered in the order met
        let mut palette: Vec<u32> = Vec::new();
        let mut joint_of = |g: u32| -> u32 {
            match palette.iter().position(|&x| x == g) {
                Some(i) => i as u32,
                None => {
                    palette.push(g);
                    (palette.len() - 1) as u32
                }
            }
        };
        for t in tris {
            let img = t.tex.and_then(|(tbp, alpha)| Some((m.set_image_at(set, tbp)?, alpha))).and_then(|(i, alpha)| {
                *image_of.entry((i, alpha)).or_insert_with(|| {
                    let im = decoded.images.entry((table, i)).or_insert_with(|| {
                        let im = br3_ti::decode(m.ti_copies.get(&table)?, i as usize)?;
                        Some(Image { name: String::new(), width: im.width, height: im.height, rgba: im.rgba })
                    });
                    let mut im = im.clone()?;
                    if !alpha {
                        solid(&mut im.rgba);
                    }
                    images.push(im);
                    Some(images.len() - 1)
                })
            });
            let first = vertices.len() as u32;
            for c in 0..3 {
                vertices.push(Vertex {
                    pos: t.pos[c],
                    normal: t.nrm[c],
                    uv: t.uv[c],
                    color: {
                        let mut col = gs_colour(t.rgba[c], t.tex.is_some());
                        // the form's FIX for the texels' alpha (the GS's C = FIX: As not used)
                        if blend & 0x100 != 0 {
                            col[3] = (blend >> 16 & 0xff) as f32 / 128.0;
                        }
                        col
                    },
                    joints: [joint_of(t.mat[c] as u32), 0, 0, 0],
                    weights: [1.0, 0.0, 0.0, 0.0],
                });
            }
            let ix = [first, first + 1, first + 2];
            let veil = over
                && blend & 0xff == 0
                && (t.rgba.iter().any(|c| c[3] < 0x80)
                    || img.is_some_and(|i| *partly.entry(i).or_insert_with(|| images.get(i).is_some_and(|im| im.rgba.iter().skip(3).step_by(4).any(|&a| (3..252).contains(&a))))));
            if !veil {
                by_image.entry(img).or_default().extend(ix);
            } else if let Some((_, run)) = veils.last_mut().filter(|(i, _)| *i == img) {
                run.extend(ix);
            } else {
                veils.push((img, ix.to_vec()));
            }
        }
        let mut indices = Vec::new();
        let mut draws = Vec::new();
        let mut keys: Vec<_> = by_image.keys().copied().collect();
        keys.sort();
        for key in keys {
            let ix = &by_image[&key];
            // (nothing to cut out: the depth test can come before the texture)
            let solid = key.and_then(|i| images.get(i)).is_none_or(|im| im.rgba.iter().skip(3).step_by(4).all(|&a| a >= 0xfc)) && ix.iter().all(|&i| vertices[i as usize].color[3] >= 1.0);
            let blend = match blend & 0xff {
                0 if solid => Blend::Opaque,
                0 => Blend::Mask,
                1 => Blend::Add,
                3 => Blend::Sub,
                _ => Blend::Alpha,
            };
            if !veiled {
                draws.push(Draw { first: indices.len() as u32, count: ix.len() as u32, image: key, blend, nearest: false, unlit: true });
                indices.extend_from_slice(ix);
            }
        }
        for (image, ix) in veils.iter().filter(|_| veiled) {
            draws.push(Draw { first: indices.len() as u32, count: ix.len() as u32, image: *image, blend: Blend::Over, nearest: false, unlit: true });
            indices.extend_from_slice(ix);
        }
        if draws.is_empty() {
            return None;
        }
        if palette.len() > MAX_PALETTE {
            log::warn!("br3: model {model:#x} part {part}: {} matrices, past the GPU's palette", palette.len());
        }
        Some((PaletteModel { vertices, indices, draws, images, nodes: Vec::new(), skins: Vec::new(), clips: HashMap::new(), clip_names: Vec::new(), palette: 0 }, palette))
    }

    /// The game's view × projection (rows, to the GS's screen: x, y about 2048, Z / W in [z min, z max] the near end
    /// the largest) as the window's clip space over the picture at `o` scaled by `k` (the 2D's mapping).
    fn clip_matrix(m: &Machine, vp: &[[f32; 4]; 4], win: [f32; 2], o: [f32; 2], k: [f32; 2]) -> Mat4 {
        let (zmin, zmax) = m.z_range();
        let game = Mat4::from_cols_array_2d(vp);
        // x: (X / W − 0x6c0)·kx + ox over the window, y: (Y / W − 0x790)·ky + oy (the field's lines), downwards
        let sx = 2.0 * k[0] / win[0];
        let tx = 2.0 * (o[0] - 0x6c0 as f32 * k[0]) / win[0] - 1.0;
        let sy = -2.0 * k[1] / win[1];
        let ty = 1.0 - 2.0 * (o[1] - 0x790 as f32 * k[1]) / win[1];
        let dz = (zmax - zmin).max(1.0);
        let to_window = Mat4::from_cols_array_2d(&[[sx, 0.0, 0.0, 0.0], [0.0, sy, 0.0, 0.0], [0.0, 0.0, -1.0 / dz, 0.0], [tx, ty, zmax / dz, 1.0]]);
        to_window * game
    }

    /// The movie's picture `index` filling the game's picture (a European movie has 512 lines, shown on the same
    /// height), black around; false when the window had no surface texture.
    fn draw_movie(&mut self, r: &mut ConsolePass, bytes: &std::sync::Arc<[u8]>, index: u32, rects: &[Rect]) -> bool {
        if self.movie.as_ref().is_none_or(|v| !std::sync::Arc::ptr_eq(&v.bytes, bytes)) {
            self.movie =
                crate::formats::pss::Movie::open(bytes.clone()).map_err(|e| log::warn!("br3: movie: {e}")).ok().map(|decoder| MovieView { bytes: bytes.clone(), decoder, decoded: 0, texture: None });
        }
        let win = [r.size()[0].max(1) as f32, r.size()[1].max(1) as f32];
        let (o, k) = Self::fit(win);
        let mut quads = Vec::new();
        let mut textures = Vec::new();
        if let Some(v) = self.movie.as_mut() {
            let mut latest = None;
            while v.decoded <= index {
                match v.decoder.next_frame() {
                    Some(px) => {
                        v.decoded += 1;
                        latest = Some(px);
                    }
                    None => break,
                }
            }
            if let Some(px) = latest {
                let (w, h) = v.decoder.size();
                v.texture = Some(r.ps2_texture(w, h, &px, false));
            }
            if let Some(t) = &v.texture {
                let (x0, y0) = (o[0], o[1]);
                let (x1, y1) = (o[0] + FIELD[0] * k[0], o[1] + FIELD[1] * k[1]);
                quads.push(Quad2 { xy: [[x0, y0], [x1, y0], [x0, y1], [x1, y1]], uv: [[0.0, 0.0], [1.0, 0.0], [0.0, 1.0], [1.0, 1.0]], col: [[1.0; 4]; 4], tex: Some(0), blend: QuadBlend::Alpha });
                textures.push(t);
            }
        }
        let clip = [o[0], o[1], o[0] + 640.0 * k[0], o[1] + FIELD[1] * k[1]];
        r.frame_ps2_quads(&[], &quads, &textures, Some(clip), rects, [0.0, 0.0, 0.0])
    }

    /// One frame of the machine's draws (and `rects` over them); false when the window had no surface texture.
    pub fn draw(&mut self, r: &mut ConsolePass, m: &Machine, rects: &[Rect]) -> bool {
        if let Some((_, bytes, index)) = m.movie_picture() {
            let bytes = bytes.clone();
            return self.draw_movie(r, &bytes, index, rects);
        }
        self.movie = None;
        if self.generation != m.textures_generation {
            self.textures.clear();
            self.parts.clear();
            self.generation = m.textures_generation;
        }
        let win = [r.size()[0].max(1) as f32, r.size()[1].max(1) as f32];
        let (o, k) = Self::fit(win);
        let over = *self.depths.get_or_insert_with(|| r.ps2_depths(&[]));
        let fixed = *self.fixed.get_or_insert_with(|| r.ps2_once(&[]));
        // the models: each drawn part an instance with the game's matrices as its joints
        let mut placed: Vec<(PartKey, usize)> = Vec::new();
        let mut decoded = Decoded::default();
        let mut once: Vec<u32> = Vec::new();
        let mut passes: Vec<(&crate::fight::br3::draw::Draw3d, u32)> = m.draws3d.iter().map(|d| (d, 0)).collect();
        if over {
            passes.extend(m.draws3d.iter().filter(|d| d.gs_blend() == crate::fight::br3::draw::GsBlend::Opaque).map(|d| (d, VEIL)));
        }
        for (d, veil) in passes {
            let clip = Self::clip_matrix(m, &d.view_projection, win, o, k);
            let n = m.ram.r32(d.model + 0xc);
            let table = m.ram.r32(d.set + 0x2c);
            let of = (m.ti_versions.get(&table).copied().unwrap_or(0), m.ram.r32(d.model + 8), n);
            for part in 0..n {
                if d.part.is_some_and(|p| p != part) || d.hidden.get(part as usize).copied().unwrap_or(false) {
                    continue;
                }
                use crate::fight::br3::draw::GsBlend;
                let (kind, fix) = match d.gs_blend() {
                    GsBlend::Opaque => (0, None),
                    GsBlend::Add(f) => (1, f),
                    GsBlend::Alpha(f) => (2, f),
                    GsBlend::Sub(f) => (3, f),
                };
                // (FIX with the instance: a fade changes it each frame, and the part stays)
                let blend = kind | veil | fix.map_or(0, |f| 0x100 | if fixed { 0x80 << 16 } else { (f as u32) << 16 });
                let key = (d.model, part, blend, table);
                if self.parts.get(&key).is_none_or(|p| p.0 != of) {
                    let made = Self::part_mesh(m, &mut decoded, key, d.set, over).map(|(b, pal)| (r.upload_ps2(&b), pal));
                    self.parts.insert(key, (of, made));
                }
                let Some((_, Some((_, palette)))) = self.parts.get(&key) else { continue };
                // the part's palette: the game's matrices it uses
                let joints: Vec<Mat4> = palette.iter().take(MAX_PALETTE).map(|&g| d.matrices.get(g as usize).map(Mat4::from_cols_array_2d).unwrap_or(Mat4::IDENTITY)).collect();
                if placed.len() == self.instances.len() {
                    self.instances.push(r.ps2_instance());
                }
                let mut game = [[0.0f32; 4]; 8];
                game[..7].copy_from_slice(&d.lights);
                // OKB_BR3NOLIGHT: the colours as stored (a check of the lighting)
                let on = if crate::base::env::var("BR3NOLIGHT").is_ok() { 0.0 } else { 1.0 };
                game[7] = [on, crate::fight::br3::draw::LIGHT_SCALE, crate::fight::br3::draw::LIGHT_MAX / 128.0, 0.0];
                if let Some(f) = fix.filter(|_| fixed) {
                    game[7][3] = (f as f32 / 128.0).max(1e-6);
                }
                let mut light = Ps2Light { ambient: 1.0, diffuse: 0.0, bright: 1.0, game, ..Ps2Light::default() };
                if on > 0.0 {
                    // (an engine without fog and scroll takes the 2 as the lights' 1)
                    light.game[7][0] = 2.0;
                    let f = d.fog.unwrap_or(crate::fight::br3::draw::Fog { colour: [0.0; 3], a: 1.0, b: 0.0 });
                    (light.dir, light.ambient, light.diffuse) = (f.colour.into(), f.a, f.b);
                    [light.game[0][3], light.game[1][3]] = d.scroll.get(part as usize).copied().unwrap_or_default();
                }
                r.set_ps2_instance(&self.instances[placed.len()], clip, Mat4::IDENTITY, &joints, light);
                if d.once {
                    once.push(placed.len() as u32);
                }
                placed.push((key, placed.len()));
            }
        }
        let mut used: Vec<(TexRef, bool)> = Vec::new();
        let mut quads = Vec::with_capacity(m.draws.len());
        // the GS's depth test (greater or equal wins): back to front among themselves, equal depths in the frame's order;
        // against the models by the engine, with their depths in the models' clip space
        let (zmin, zmax) = m.z_range();
        let depth = |d: &crate::fight::br3::draw::Draw2d| if d.tested { ((zmax - d.z as f32) / (zmax - zmin).max(1.0)).clamp(0.0, 1.0) } else { 0.0 };
        let mut depths = Vec::with_capacity(m.draws.len());
        let mut order: Vec<&crate::fight::br3::draw::Draw2d> = m.draws.iter().collect();
        order.sort_by_key(|d| d.z);
        for d in order {
            use crate::fight::br3::draw::{gs_blend, GsBlend};
            let (blend, fix) = match gs_blend(d.prim & 0x40 != 0, d.alpha) {
                GsBlend::Add(f) => (QuadBlend::Add, f),
                GsBlend::Sub(f) if over => (QuadBlend::Sub, f),
                GsBlend::Alpha(f) | GsBlend::Sub(f) => (QuadBlend::Alpha, f),
                GsBlend::Opaque => (QuadBlend::Alpha, None),
            };
            let picture = d.tex.map(|t| (t, fix.is_some() || !d.tex_alpha));
            let tex = picture.and_then(|t| {
                self.texture(r, m, t)?;
                let i = used.iter().position(|u| *u == t).unwrap_or_else(|| {
                    used.push(t);
                    used.len() - 1
                });
                Some(i)
            });
            let size = picture.and_then(|t| self.textures.get(&t)?.1.as_ref().map(|e| e.1)).unwrap_or([1.0, 1.0]);
            let yoff = if d.halved { 0x790 as f32 } else { 0x720 as f32 };
            let xy = d.xy.map(|p| [o[0] + (p[0] - 0x6c0 as f32) * k[0], o[1] + (p[1] - yoff) * k[1]]);
            let uv = d.uv.map(|p| [p[0] / size[0], p[1] / size[1]]);
            let mut col = match d.shade {
                Some(s) => s.map(|c| gs_colour(c, d.tex.is_some())),
                None => [gs_colour(d.rgba, d.tex.is_some()); 4],
            };
            if let Some(f) = fix {
                col.iter_mut().for_each(|c| c[3] = f as f32 / 128.0);
            }
            quads.push(Quad2 { xy, uv, col, tex, blend });
            depths.push(depth(d));
        }
        if over {
            r.ps2_depths(&depths);
        }
        // (an engine without it darkens where a shadow's parts lie over each other)
        r.ps2_once(&once);
        let textures: Vec<&Ps2Texture> = used.iter().filter_map(|t| self.textures.get(t)?.1.as_ref().map(|e| &e.0)).collect();
        let c = m.clear_colour();
        let clip = [o[0], o[1], o[0] + 640.0 * k[0], o[1] + FIELD[1] * k[1]];
        let items: Vec<(&Ps2Model, &Ps2Instance)> = placed.iter().filter_map(|(key, i)| Some((&self.parts.get(key)?.1.as_ref()?.0, &self.instances[*i]))).collect();
        r.frame_ps2_quads(&items, &quads, &textures, Some(clip), rects, [c[0] as f64 / 255.0, c[1] as f64 / 255.0, c[2] as f64 / 255.0])
    }
}

#[cfg(test)]
mod tests {
    use super::gs_colour;

    #[test]
    fn an_untextured_colour_is_the_pixels_own() {
        assert_eq!(gs_colour([128, 64, 255, 128], true), [1.0, 0.5, 255.0 / 128.0, 1.0]);
        assert_eq!(gs_colour([255, 51, 0, 64], false), [1.0, 0.2, 0.0, 0.5]);
    }
}
