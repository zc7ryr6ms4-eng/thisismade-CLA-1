//! Rendert die echte Oberfläche von thisismade CLA-1 ohne GPU als PNG.
//! Gleicher Zeichencode wie im Plugin (`editor::paint`), egui → Dreiecke → Software-Rasterizer.
//!
//! Aufruf: cargo run --release -p cla1_render -- vorschau.png [skalierung]

use nih_plug::prelude::*;
use nih_plug_egui::egui::{self, epaint, Color32, ImageData, Pos2, Rect, TextureId};
use std::collections::HashMap;
use std::sync::Arc;
use thisismade_cla1::editor::{self, HEIGHT, WIDTH};
use thisismade_cla1::{Cla1Params, Meters};

/// GuiContext ohne Host – Parameteränderungen werden ignoriert.
struct NoHost;

impl GuiContext for NoHost {
    fn plugin_api(&self) -> PluginApi {
        PluginApi::Standalone
    }
    fn request_resize(&self) -> bool {
        false
    }
    unsafe fn raw_begin_set_parameter(&self, _param: ParamPtr) {}
    unsafe fn raw_set_parameter_normalized(&self, _param: ParamPtr, _normalized: f32) {}
    unsafe fn raw_end_set_parameter(&self, _param: ParamPtr) {}
    fn get_state(&self) -> PluginState {
        unimplemented!("im Vorschau-Renderer nicht benötigt")
    }
    fn set_state(&self, _state: PluginState) {}
}

struct Texture {
    w: usize,
    h: usize,
    px: Vec<Color32>,
}

impl Texture {
    /// Bilineares Abtasten (vormultipliziertes sRGB, wie egui es liefert).
    fn sample(&self, u: f32, v: f32) -> [f32; 4] {
        let x = (u * self.w as f32 - 0.5).clamp(0.0, (self.w - 1) as f32);
        let y = (v * self.h as f32 - 0.5).clamp(0.0, (self.h - 1) as f32);
        let (x0, y0) = (x.floor() as usize, y.floor() as usize);
        let (x1, y1) = ((x0 + 1).min(self.w - 1), (y0 + 1).min(self.h - 1));
        let (fx, fy) = (x - x0 as f32, y - y0 as f32);
        let g = |xx: usize, yy: usize| {
            let c = self.px[yy * self.w + xx];
            [c.r() as f32, c.g() as f32, c.b() as f32, c.a() as f32]
        };
        let (a, b, c, d) = (g(x0, y0), g(x1, y0), g(x0, y1), g(x1, y1));
        let mut o = [0.0; 4];
        for i in 0..4 {
            let top = a[i] + (b[i] - a[i]) * fx;
            let bot = c[i] + (d[i] - c[i]) * fx;
            o[i] = (top + (bot - top) * fy) / 255.0;
        }
        o
    }
}

fn apply_delta(textures: &mut HashMap<TextureId, Texture>, id: TextureId, delta: &epaint::ImageDelta) {
    let (w, h, px): (usize, usize, Vec<Color32>) = match &delta.image {
        ImageData::Color(img) => (img.size[0], img.size[1], img.pixels.clone()),
        ImageData::Font(img) => (img.size[0], img.size[1], img.srgba_pixels(None).collect()),
    };
    match delta.pos {
        None => {
            textures.insert(id, Texture { w, h, px });
        }
        Some([ox, oy]) => {
            let t = textures.get_mut(&id).expect("Teil-Update ohne Textur");
            for y in 0..h {
                for x in 0..w {
                    t.px[(oy + y) * t.w + ox + x] = px[y * w + x];
                }
            }
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let out = args.get(1).cloned().unwrap_or_else(|| "vorschau.png".into());
    let scale: f32 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(2.0);

    let params = Arc::new(Cla1Params::default());
    let meters = Arc::new(Meters::default());
    // Beispielwerte: Gesang mit ~7,5 dB Regelung
    meters.gr_db.store(7.5);
    meters.light.store(0.62);
    meters.memory.store(0.35);
    meters.out_db.store(-19.0);
    meters.in_db.store(-12.0);
    meters.auto_db.store(6.8);

    let host = NoHost;
    let setter = ParamSetter::new(&host);

    let ctx = egui::Context::default();
    ctx.set_visuals(egui::Visuals::light());
    ctx.set_pixels_per_point(scale);
    let (w, h) = (WIDTH as f32, HEIGHT as f32);

    let mut textures: HashMap<TextureId, Texture> = HashMap::new();
    let mut last = None;
    // mehrere Durchläufe, damit Schriften und Layout stehen
    for _ in 0..3 {
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(w, h))),
            ..Default::default()
        };
        let output = ctx.run(input, |ctx| editor::paint(ctx, &params, &meters, &setter));
        for (id, delta) in &output.textures_delta.set {
            apply_delta(&mut textures, *id, delta);
        }
        last = Some(output);
    }
    let output = last.unwrap();
    let ppp = output.pixels_per_point;
    let prims = ctx.tessellate(output.shapes, ppp);

    let (pw, ph) = ((w * ppp).round() as usize, (h * ppp).round() as usize);
    let mut buf = vec![[1.0f32, 1.0, 1.0, 1.0]; pw * ph];

    for prim in &prims {
        let epaint::Primitive::Mesh(mesh) = &prim.primitive else { continue };
        let Some(tex) = textures.get(&mesh.texture_id) else { continue };
        let clip = prim.clip_rect;
        let (cx0, cy0) = ((clip.min.x * ppp).max(0.0), (clip.min.y * ppp).max(0.0));
        let (cx1, cy1) = ((clip.max.x * ppp).min(pw as f32), (clip.max.y * ppp).min(ph as f32));
        for tri in mesh.indices.chunks_exact(3) {
            let v = [
                &mesh.vertices[tri[0] as usize],
                &mesh.vertices[tri[1] as usize],
                &mesh.vertices[tri[2] as usize],
            ];
            let p: Vec<(f32, f32)> = v.iter().map(|q| (q.pos.x * ppp, q.pos.y * ppp)).collect();
            let area = (p[1].0 - p[0].0) * (p[2].1 - p[0].1) - (p[2].0 - p[0].0) * (p[1].1 - p[0].1);
            if area.abs() < 1e-9 {
                continue;
            }
            let minx = p.iter().map(|q| q.0).fold(f32::MAX, f32::min).max(cx0).floor() as i64;
            let maxx = p.iter().map(|q| q.0).fold(f32::MIN, f32::max).min(cx1).ceil() as i64;
            let miny = p.iter().map(|q| q.1).fold(f32::MAX, f32::min).max(cy0).floor() as i64;
            let maxy = p.iter().map(|q| q.1).fold(f32::MIN, f32::max).min(cy1).ceil() as i64;
            for y in miny.max(0)..maxy.min(ph as i64) {
                for x in minx.max(0)..maxx.min(pw as i64) {
                    let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
                    if fx < cx0 || fx >= cx1 || fy < cy0 || fy >= cy1 {
                        continue;
                    }
                    let w0 = ((p[1].0 - fx) * (p[2].1 - fy) - (p[2].0 - fx) * (p[1].1 - fy)) / area;
                    let w1 = ((p[2].0 - fx) * (p[0].1 - fy) - (p[0].0 - fx) * (p[2].1 - fy)) / area;
                    let w2 = 1.0 - w0 - w1;
                    if w0 < -1e-4 || w1 < -1e-4 || w2 < -1e-4 {
                        continue;
                    }
                    let u = w0 * v[0].uv.x + w1 * v[1].uv.x + w2 * v[2].uv.x;
                    let vv = w0 * v[0].uv.y + w1 * v[1].uv.y + w2 * v[2].uv.y;
                    let t = tex.sample(u, vv);
                    let mut src = [0.0f32; 4];
                    for i in 0..4 {
                        let ci = |c: Color32| [c.r(), c.g(), c.b(), c.a()][i] as f32 / 255.0;
                        let vc = w0 * ci(v[0].color) + w1 * ci(v[1].color) + w2 * ci(v[2].color);
                        src[i] = vc * t[i];
                    }
                    let d = &mut buf[y as usize * pw + x as usize];
                    for i in 0..4 {
                        d[i] = src[i] + d[i] * (1.0 - src[3]);
                    }
                }
            }
        }
    }

    let bytes: Vec<u8> = buf
        .iter()
        .flat_map(|c| [c[0], c[1], c[2]].map(|x| (x.clamp(0.0, 1.0) * 255.0).round() as u8))
        .collect();
    let file = std::io::BufWriter::new(std::fs::File::create(&out).expect("Datei"));
    let mut enc = png::Encoder::new(file, pw as u32, ph as u32);
    enc.set_color(png::ColorType::Rgb);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header().unwrap().write_image_data(&bytes).unwrap();
    println!("{out}: {pw}×{ph} px, {} Dreiecks-Netze", prims.len());
}
