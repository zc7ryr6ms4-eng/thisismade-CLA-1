//! Oberfläche im Stil des thisismade CDP-2: helle Platte, Punktraster, feine Linien,
//! nummerierte Sektionen, Orange als Akzent, schwarzes Display mit roten 7-Segment-Ziffern.
//! Anstelle der Disc sitzt links die Opto-Zelle, die mit der Regelung aufleuchtet.

use crate::{Cla1Params, MeterMode, Meters, Mode};
use cla1_dsp::Settings;
use nih_plug::prelude::*;
use nih_plug_egui::egui::{
    self, pos2, vec2, Align2, Color32, FontId, Id, Painter, Pos2, Rect, Sense, Stroke, StrokeKind,
};
use nih_plug_egui::{create_egui_editor, EguiState};
use std::f32::consts::PI;
use std::sync::Arc;

pub const WIDTH: u32 = 980;
pub const HEIGHT: u32 = 470;

const fn rgb(r: u8, g: u8, b: u8) -> Color32 {
    Color32::from_rgb(r, g, b)
}

// Farben 1:1 aus design.rs des CDP-2
const WINDOW: Color32 = rgb(232, 232, 230);
const BODY: Color32 = rgb(244, 244, 242);
const LINE: Color32 = rgb(189, 189, 191);
const DOT: Color32 = rgb(204, 204, 207);
const TXT_M: Color32 = rgb(31, 31, 33);
const TXT_DIM: Color32 = rgb(128, 128, 133);
const KEY: Color32 = rgb(251, 251, 250);
const WELL: Color32 = rgb(230, 230, 228);
const GROOVE: Color32 = rgb(214, 214, 214);
const ORANGE: Color32 = rgb(255, 102, 0);
const ORANGE_DIM: Color32 = rgb(219, 204, 191);
const SEG_ON: Color32 = rgb(255, 33, 20);
const SEG_OFF: Color32 = rgb(51, 10, 9);
const DISPLAY: Color32 = rgb(17, 13, 12);

pub fn default_state() -> Arc<EguiState> {
    EguiState::from_size(WIDTH, HEIGHT)
}

pub fn create(params: Arc<Cla1Params>, meters: Arc<Meters>) -> Option<Box<dyn Editor>> {
    create_egui_editor(
        params.editor_state.clone(),
        (),
        |ctx, _| {
            ctx.set_visuals(egui::Visuals::light());
        },
        move |ctx, setter, _| {
            paint(ctx, &params, &meters, setter);
            ctx.request_repaint();
        },
    )
}

/// Zeichnet die komplette Oberfläche in einen egui-Kontext (auch für Vorschaubilder genutzt).
pub fn paint(ctx: &egui::Context, params: &Cla1Params, meters: &Meters, setter: &ParamSetter) {
    egui::CentralPanel::default()
        .frame(egui::Frame::NONE.fill(WINDOW))
        .show(ctx, |ui| draw(ui, params, meters, setter));
}

// ------------------------------------------------------------------ Zeichenhilfen
fn mono(p: &Painter, s: &str, pos: Pos2, size: f32, c: Color32, a: Align2) -> Rect {
    p.text(pos, a, s, FontId::monospace(size), c)
}

fn sans(p: &Painter, s: &str, pos: Pos2, size: f32, c: Color32, a: Align2, bold: bool) {
    p.text(pos, a, s, FontId::proportional(size), c);
    if bold {
        p.text(pos + vec2(0.6, 0.0), a, s, FontId::proportional(size), c);
    }
}

fn line(p: &Painter, a: Pos2, b: Pos2, c: Color32, w: f32) {
    p.line_segment([a, b], Stroke::new(w, c));
}

fn polar(c: Pos2, r: f32, a: f32) -> Pos2 {
    pos2(c.x + r * a.cos(), c.y + r * a.sin())
}

/// Knopfwinkel: −135° … +135° (0 = oben), als Bildschirmwinkel.
fn knob_angle(norm: f32) -> f32 {
    (-135.0 + 270.0 * norm) * PI / 180.0 - PI / 2.0
}

/// Pill-Taste wie „open/files/cd“ beim CDP-2; optional mit LED-Quadrat.
fn pill(p: &Painter, r: Rect, label: &str, active: bool, led: Option<bool>) {
    let rad = r.height() / 2.0;
    p.rect(r, rad, KEY, Stroke::new(1.0_f32, if active { ORANGE } else { LINE }), StrokeKind::Inside);
    let col = if active { ORANGE } else { TXT_M };
    match led {
        Some(on) => {
            mono(p, label, pos2(r.center().x - 6.0, r.center().y), 10.5, col, Align2::CENTER_CENTER);
            let l = pos2(r.right() - 13.0, r.center().y);
            p.rect_filled(Rect::from_center_size(l, vec2(6.0, 6.0)), 0.0, if on { ORANGE } else { ORANGE_DIM });
        }
        None => {
            mono(p, label, r.center(), 10.5, col, Align2::CENTER_CENTER);
        }
    }
}

/// 7-Segment-Ziffer (a–g) als flache Balken.
#[allow(clippy::too_many_arguments)]
fn seg_digit(p: &Painter, x: f32, y: f32, w: f32, h: f32, ch: char, on: Color32, off: Color32) {
    const MAP: [(char, u8); 13] = [
        ('0', 0b0111111),
        ('1', 0b0000110),
        ('2', 0b1011011),
        ('3', 0b1001111),
        ('4', 0b1100110),
        ('5', 0b1101101),
        ('6', 0b1111101),
        ('7', 0b0000111),
        ('8', 0b1111111),
        ('9', 0b1101111),
        ('-', 0b1000000),
        (' ', 0),
        ('E', 0b1111001),
    ];
    let bits = MAP.iter().find(|(c, _)| *c == ch).map(|(_, b)| *b).unwrap_or(0);
    let t = (h * 0.11).max(2.0); // Strichstärke
    let g = t * 0.35; // Fuge
    let hh = h / 2.0;
    let segs = [
        Rect::from_min_size(pos2(x + t * 0.5 + g, y), vec2(w - t - 2.0 * g, t)), // a
        Rect::from_min_size(pos2(x + w - t, y + t * 0.5 + g), vec2(t, hh - t * 0.5 - 2.0 * g)), // b
        Rect::from_min_size(pos2(x + w - t, y + hh + g), vec2(t, hh - t * 0.5 - 2.0 * g)), // c
        Rect::from_min_size(pos2(x + t * 0.5 + g, y + h - t), vec2(w - t - 2.0 * g, t)), // d
        Rect::from_min_size(pos2(x, y + hh + g), vec2(t, hh - t * 0.5 - 2.0 * g)), // e
        Rect::from_min_size(pos2(x, y + t * 0.5 + g), vec2(t, hh - t * 0.5 - 2.0 * g)), // f
        Rect::from_min_size(pos2(x + t * 0.5 + g, y + hh - t / 2.0), vec2(w - t - 2.0 * g, t)), // g
    ];
    for (i, r) in segs.iter().enumerate() {
        let lit = bits & (1 << i) != 0;
        p.rect_filled(*r, t * 0.3, if lit { on } else { off });
    }
}

/// Zeichenkette als 7-Segment-Feld; ‚.‘ setzt einen Punkt hinter die vorige Ziffer.
fn seg_string(p: &Painter, x: f32, y: f32, h: f32, s: &str) {
    let w = h * 0.52;
    let step = w + h * 0.16;
    let mut cx = x;
    let mut prev: Option<f32> = None;
    for ch in s.chars() {
        if ch == '.' {
            if let Some(px) = prev {
                let d = h * 0.1;
                p.rect_filled(
                    Rect::from_min_size(pos2(px + w + h * 0.03, y + h - d), vec2(d, d)),
                    0.0,
                    SEG_ON,
                );
            }
            continue;
        }
        seg_digit(p, cx, y, w, h, ch, SEG_ON, SEG_OFF);
        prev = Some(cx);
        cx += step;
    }
}

fn led_bar(p: &Painter, x0: f32, x1: f32, y: f32, lit: usize, n: usize, red_from: usize) {
    let step = (x1 - x0) / n as f32;
    for i in 0..n {
        let r = Rect::from_min_size(pos2(x0 + i as f32 * step, y), vec2(step - 2.5, 9.0));
        let on = i < lit;
        let col = if on {
            if i >= red_from {
                ORANGE
            } else {
                SEG_ON
            }
        } else {
            SEG_OFF
        };
        p.rect_filled(r, 0.0, col);
    }
}

// ------------------------------------------------------------------ Bedienelemente
fn knob<P: Param>(
    ui: &mut egui::Ui,
    setter: &ParamSetter,
    param: &P,
    id: &str,
    c: Pos2,
    r: f32,
    value_text: &str,
) {
    let resp = ui.interact(
        Rect::from_center_size(c, vec2(2.0 * r + 30.0, 2.0 * r + 30.0)),
        Id::new(id),
        Sense::click_and_drag(),
    );
    let fine = ui.input(|i| i.modifiers.shift);
    if resp.double_clicked() {
        setter.begin_set_parameter(param);
        setter.set_parameter_normalized(param, param.default_normalized_value());
        setter.end_set_parameter(param);
    } else {
        if resp.drag_started() {
            setter.begin_set_parameter(param);
        }
        if resp.dragged() {
            let d = resp.drag_delta();
            let delta = (d.x - d.y) * if fine { 0.0008 } else { 0.004 };
            if delta != 0.0 {
                let v = (param.unmodulated_normalized_value() + delta).clamp(0.0, 1.0);
                setter.set_parameter_normalized(param, v);
            }
        }
        if resp.drag_stopped() {
            setter.end_set_parameter(param);
        }
        if resp.hovered() && !resp.dragged() {
            let scroll = ui.input(|i| i.raw_scroll_delta.y);
            if scroll != 0.0 {
                // proportional zur Scroll-Menge (Trackpads senden viele kleine Schritte)
                let step = (scroll / 50.0).clamp(-1.0, 1.0) * if fine { 0.004 } else { 0.02 };
                let v = (param.unmodulated_normalized_value() + step).clamp(0.0, 1.0);
                setter.begin_set_parameter(param);
                setter.set_parameter_normalized(param, v);
                setter.end_set_parameter(param);
            }
        }
    }

    let p = ui.painter();
    let norm = param.unmodulated_normalized_value();
    // Skala wie beim VOLUME-Knopf des CDP-2
    let ticks = 21;
    for k in 0..ticks {
        let t = k as f32 / (ticks - 1) as f32;
        let a = knob_angle(t);
        let lit = t <= norm + 1e-4;
        let long = k % 5 == 0;
        let (r0, r1) = (r + 7.0, r + if long { 15.0 } else { 12.0 });
        line(p, polar(c, r0, a), polar(c, r1, a), if lit { ORANGE } else { LINE }, if long { 1.6 } else { 1.2 });
    }
    // Körper
    p.circle(c + vec2(0.0, 2.0), r, rgb(225, 225, 223), Stroke::NONE);
    p.circle(c, r, KEY, Stroke::new(1.0_f32, LINE));
    p.circle_stroke(c, r * 0.78, Stroke::new(1.0_f32, rgb(236, 236, 235)));
    // Zeiger
    let a = knob_angle(norm);
    line(p, polar(c, r * 0.48, a), polar(c, r * 0.9, a), ORANGE, 3.0);
    // Wert
    mono(p, value_text, pos2(c.x, c.y + r + 27.0), 11.0, TXT_M, Align2::CENTER_CENTER);
}

/// Beschriftung der Skalenenden (links unten / rechts unten am Knopf).
fn knob_ends(p: &Painter, c: Pos2, r: f32, lo: &str, hi: &str) {
    let d = r + 24.0;
    mono(p, lo, polar(c, d, knob_angle(0.0)), 8.5, TXT_DIM, Align2::CENTER_CENTER);
    mono(p, hi, polar(c, d, knob_angle(1.0)), 8.5, TXT_DIM, Align2::CENTER_CENTER);
}

fn pill_button(ui: &mut egui::Ui, id: &str, r: Rect, label: &str, active: bool, led: Option<bool>) -> bool {
    let resp = ui.interact(r, Id::new(id), Sense::click());
    pill(ui.painter(), r, label, active, led);
    resp.clicked()
}

fn set_enum<T: Enum + PartialEq + 'static>(setter: &ParamSetter, param: &EnumParam<T>, v: T) {
    setter.begin_set_parameter(param);
    setter.set_parameter(param, v);
    setter.end_set_parameter(param);
}

// ------------------------------------------------------------------ Gesamtbild
fn draw(ui: &mut egui::Ui, params: &Cla1Params, meters: &Meters, setter: &ParamSetter) {
    let w = WIDTH as f32;
    let h = HEIGHT as f32;
    let dev = Rect::from_min_max(pos2(8.0, 6.0), pos2(w - 8.0, h - 12.0));

    let gr = meters.gr_db.load().max(0.0);
    let light = meters.light.load().clamp(0.0, 1.0);
    let memory = meters.memory.load().clamp(0.0, 1.0);
    let out_db = meters.out_db.load();
    let bypassed = params.bypass.value();
    let mode = params.mode.value();
    let meter_mode = params.meter.value();

    {
        let p = ui.painter();
        // Gehäuse: flache Platte mit Schatten
        p.rect_filled(dev.translate(vec2(0.0, 6.0)), 14.0, Color32::from_black_alpha(46));
        p.rect(dev, 14.0, BODY, Stroke::new(1.2_f32, rgb(204, 204, 207)), StrokeKind::Inside);

        // Punktraster links
        let cell_c = pos2(206.0, 268.0);
        let well_r = 168.0;
        let mut y = dev.top() + 13.0;
        while y < dev.bottom() - 8.0 {
            let mut x = dev.left() + 13.0;
            while x < 404.0 {
                if (pos2(x, y) - cell_c).length() > well_r + 10.0 {
                    p.circle_filled(pos2(x, y), 1.1, DOT);
                }
                x += 16.0;
            }
            y += 16.0;
        }

        // Trennlinien
        line(p, pos2(414.0, dev.top() + 14.0), pos2(414.0, dev.bottom() - 14.0), LINE, 1.0);
        line(p, pos2(424.0, 236.0), pos2(dev.right() - 14.0, 236.0), LINE, 1.0);
        for x in [588.0, 752.0, 862.0] {
            line(p, pos2(x, 236.0), pos2(x, dev.bottom() - 14.0), LINE, 1.0);
        }

        // Name und Modell
        sans(p, "thisismade", pos2(30.0, 42.0), 24.0, TXT_M, Align2::LEFT_BOTTOM, true);
        mono(p, "CLA-1 / OPTICAL LEVELING AMPLIFIER", pos2(31.0, 60.0), 10.0, TXT_DIM, Align2::LEFT_BOTTOM);
        let tag = Rect::from_min_size(pos2(338.0, 30.0), vec2(54.0, 14.0));
        p.rect_stroke(tag, 7.0, Stroke::new(1.0_f32, ORANGE), StrokeKind::Inside);
        mono(p, "OPTO", tag.center(), 9.0, ORANGE, Align2::CENTER_CENTER);

        // ---- Opto-Zelle (an der Stelle der Disc)
        p.circle(cell_c, well_r, WELL, Stroke::new(1.0_f32, LINE));
        let mut rr = 80.0;
        while rr < well_r - 6.0 {
            p.circle_stroke(cell_c, rr, Stroke::new(1.0_f32, GROOVE));
            rr += 18.0;
        }
        for k in 0..12 {
            let a = 2.0 * PI * k as f32 / 12.0;
            line(p, polar(cell_c, well_r - 10.0, a), polar(cell_c, well_r - 2.0, a), TXT_DIM, 1.0);
        }
        let disc_r = 142.0;
        p.circle(cell_c, disc_r, KEY, Stroke::new(1.0_f32, LINE));
        p.circle_stroke(cell_c, disc_r - 12.0, Stroke::new(1.0_f32, rgb(226, 226, 225)));
        // Leuchten der Zelle
        // im Gamma-Raum vormultipliziert, damit das Leuchten orange bleibt (nicht gelb)
        let steps = 22;
        for i in 0..steps {
            let t = i as f32 / steps as f32;
            let r = 100.0 * (1.0 - t) + 26.0;
            let a = (light * 0.10 * (0.4 + t)).clamp(0.0, 1.0);
            let pm = |c: f32| (c * a).round() as u8;
            p.circle_filled(
                cell_c,
                r,
                Color32::from_rgba_premultiplied(pm(255.0), pm(102.0), 0, pm(255.0)),
            );
        }
        p.circle(cell_c, 60.0, rgb(238, 238, 236), Stroke::new(1.0_f32, LINE));
        p.circle(cell_c, 24.0, rgb(222, 222, 221), Stroke::new(1.0_f32, LINE));
        let core = Color32::from_rgb(255, (150.0 - 48.0 * light) as u8, (80.0 * (1.0 - light)) as u8);
        p.circle_filled(cell_c, 7.0 + 3.0 * light, if bypassed { ORANGE_DIM } else { core });
        mono(p, "t4 · opto cell", pos2(cell_c.x, cell_c.y - 92.0), 12.0, TXT_M, Align2::CENTER_CENTER);
        mono(
            p,
            &format!("memory {:>3.0} %", memory * 100.0),
            pos2(cell_c.x, cell_c.y + 84.0),
            10.0,
            TXT_DIM,
            Align2::CENTER_CENTER,
        );
        mono(p, "thisismade / cla-1", pos2(cell_c.x, cell_c.y + 104.0), 10.0, TXT_M, Align2::CENTER_CENTER);
        // Skala 0–20 dB GR am Rand und orangener Reiter als Anzeiger
        for (i, lbl) in ["0", "5", "10", "15", "20"].iter().enumerate() {
            let a = knob_angle(i as f32 / 4.0);
            mono(p, lbl, polar(cell_c, disc_r - 24.0, a), 9.0, TXT_DIM, Align2::CENTER_CENTER);
        }
        let a = knob_angle((gr / 20.0).clamp(0.0, 1.0));
        let tang = vec2(-a.sin(), a.cos()) * 8.0;
        let m = polar(cell_c, disc_r - 6.0, a);
        line(p, m - tang, m + tang, ORANGE, 7.0);

        // ---- Display
        let d = Rect::from_min_max(pos2(430.0, 66.0), pos2(dev.right() - 20.0, 220.0));
        p.rect_filled(d, 6.0, DISPLAY);
        let (lbl, val) = match meter_mode {
            MeterMode::GainReduction => ("GAIN REDUCTION dB", -gr),
            MeterMode::Plus4 => ("OUTPUT  VU  +4", out_db + 18.0),
            MeterMode::Plus10 => ("OUTPUT  VU  +10", out_db + 12.0),
        };
        let x0 = d.left() + 20.0;
        mono(p, lbl, pos2(x0, d.top() + 20.0), 11.0, SEG_ON, Align2::LEFT_CENTER);
        let v = val.clamp(-99.9, 99.9);
        let txt = if v.abs() < 0.05 { "  0.0".to_string() } else { format!("{v:>5.1}") };
        seg_string(p, x0, d.top() + 32.0, 52.0, &txt);

        let x1 = d.left() + 232.0;
        mono(p, "PEAK", pos2(x1, d.top() + 20.0), 11.0, SEG_ON, Align2::LEFT_CENTER);
        seg_string(p, x1, d.top() + 38.0, 34.0, &format!("{:>3.0}", params.peak_reduction.value()));
        let x2 = d.left() + 314.0;
        mono(p, "GAIN dB", pos2(x2, d.top() + 20.0), 11.0, SEG_ON, Align2::LEFT_CENTER);
        let g_db = Settings::gain_knob_to_db(params.gain.value() as f64) as f32;
        seg_string(p, x2, d.top() + 38.0, 34.0, &format!("{g_db:>5.1}"));

        // Statusanzeigen rechts (wie REPEAT/SHUFFLE/KEY LOCK)
        let xr = d.right() - 16.0;
        let st = [
            ("COMPRESS", mode == Mode::Compress && !bypassed),
            ("LIMIT", mode == Mode::Limit && !bypassed),
            ("EMPHASIS", params.emphasis.value() > 0.5 && !bypassed),
            ("MIX", params.mix.value() < 99.5 && !bypassed),
            ("BYPASS", bypassed),
        ];
        for (i, (name, on)) in st.iter().enumerate() {
            mono(
                p,
                name,
                pos2(xr, d.top() + 20.0 + 14.5 * i as f32),
                11.0,
                if *on { SEG_ON } else { rgb(95, 22, 18) },
                Align2::RIGHT_CENTER,
            );
        }

        // Pegelbalken
        let bx0 = d.left() + 42.0;
        let bx1 = d.right() - 16.0;
        mono(p, "GR", pos2(x0, d.bottom() - 34.0), 10.0, SEG_ON, Align2::LEFT_CENTER);
        led_bar(p, bx0, bx1, d.bottom() - 39.0, ((gr / 20.0) * 30.0).round() as usize, 30, 30);
        let vu = out_db + if meter_mode == MeterMode::Plus10 { 12.0 } else { 18.0 };
        mono(p, "VU", pos2(x0, d.bottom() - 18.0), 10.0, SEG_ON, Align2::LEFT_CENTER);
        let lit_vu = (((vu + 20.0) / 23.0) * 30.0).clamp(0.0, 30.0).round() as usize;
        led_bar(p, bx0, bx1, d.bottom() - 23.0, lit_vu, 30, 26);

        // Sektionsbeschriftungen
        for (x, n, t) in [
            (432.0, "01", "GAIN"),
            (596.0, "02", "PEAK REDUCTION"),
            (760.0, "03", "EMPHASIS"),
            (870.0, "04", "MIX"),
        ] {
            mono(p, &format!("{n}  {t}"), pos2(x, 250.0), 9.0, TXT_DIM, Align2::LEFT_CENTER);
        }
        // kleines Logo-Kästchen wie „mpris“
        p.rect_filled(Rect::from_center_size(pos2(dev.right() - 52.0, 40.0), vec2(6.0, 6.0)), 0.0, ORANGE);
        mono(p, "vst3", pos2(dev.right() - 44.0, 40.0), 9.0, TXT_DIM, Align2::LEFT_CENTER);
    }

    // ---- Tasten oben (wie open/files/cd/output/help/power)
    let y = 28.0;
    let hgt = 24.0;
    let mut x = 430.0;
    let mut next = |wd: f32| {
        let r = Rect::from_min_size(pos2(x, y), vec2(wd, hgt));
        x += wd + 8.0;
        r
    };
    let r_comp = next(88.0);
    let r_lim = next(70.0);
    let r_gr = next(48.0);
    let r_p4 = next(48.0);
    let r_p10 = next(52.0);
    let r_pow = next(66.0);

    if pill_button(ui, "compress", r_comp, "compress", false, Some(mode == Mode::Compress)) {
        set_enum(setter, &params.mode, Mode::Compress);
    }
    if pill_button(ui, "limit", r_lim, "limit", false, Some(mode == Mode::Limit)) {
        set_enum(setter, &params.mode, Mode::Limit);
    }
    if pill_button(ui, "m_gr", r_gr, "gr", meter_mode == MeterMode::GainReduction, None) {
        set_enum(setter, &params.meter, MeterMode::GainReduction);
    }
    if pill_button(ui, "m_p4", r_p4, "+4", meter_mode == MeterMode::Plus4, None) {
        set_enum(setter, &params.meter, MeterMode::Plus4);
    }
    if pill_button(ui, "m_p10", r_p10, "+10", meter_mode == MeterMode::Plus10, None) {
        set_enum(setter, &params.meter, MeterMode::Plus10);
    }
    if pill_button(ui, "power", r_pow, "power", !bypassed, None) {
        setter.begin_set_parameter(&params.bypass);
        setter.set_parameter(&params.bypass, !bypassed);
        setter.end_set_parameter(&params.bypass);
    }

    // ---- Knöpfe
    let ky = 336.0;
    let gain_txt = format!("{:+.1} dB", Settings::gain_knob_to_db(params.gain.value() as f64));
    knob(ui, setter, &params.gain, "k_gain", pos2(508.0, ky), 50.0, &gain_txt);
    let pr_txt = format!("{:.0}", params.peak_reduction.value());
    knob(ui, setter, &params.peak_reduction, "k_peak", pos2(670.0, ky), 50.0, &pr_txt);
    let em_txt = format!("{:.0}", params.emphasis.value());
    knob(ui, setter, &params.emphasis, "k_emph", pos2(807.0, ky), 34.0, &em_txt);
    let mix_txt = format!("{:.0} %", params.mix.value());
    knob(ui, setter, &params.mix, "k_mix", pos2(912.0, ky), 34.0, &mix_txt);

    // Hinweis unter den kleinen Knöpfen
    let p = ui.painter();
    knob_ends(p, pos2(508.0, ky), 50.0, "-10", "+30");
    knob_ends(p, pos2(670.0, ky), 50.0, "0", "100");
    knob_ends(p, pos2(807.0, ky), 34.0, "flat", "hf");
    knob_ends(p, pos2(912.0, ky), 34.0, "dry", "wet");
}
