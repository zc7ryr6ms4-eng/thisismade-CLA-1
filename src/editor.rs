//! Oberfläche von thisismade CLA-1.
//!
//! Aufbau eines Opto-Leveler-Racks – großes VU-Meter in der Mitte, GAIN links,
//! PEAK REDUCTION rechts, Schalter darunter – gezeichnet in der Formensprache und Farbpalette
//! des thisismade COD-1 (helle Platte, Punktraster, weiße Knöpfe mit orangener Skala,
//! schwarzes Display mit roter Skala).

use crate::{Cla1Params, MeterMode, Meters, Mode};
use cla1_dsp::Settings;
use nih_plug::prelude::*;
use nih_plug_egui::egui::{
    self, pos2, vec2, Align2, Color32, FontId, Id, Painter, Pos2, Rect, Sense, Shape, Stroke,
    StrokeKind,
};
use nih_plug_egui::{create_egui_editor, EguiState};
use std::f32::consts::PI;
use std::sync::Arc;

pub const WIDTH: u32 = 1000;
pub const HEIGHT: u32 = 460;

const fn rgb(r: u8, g: u8, b: u8) -> Color32 {
    Color32::from_rgb(r, g, b)
}

/// Palette 1:1 aus thisismade COD-1 (Source/PluginEditor.h, namespace pal)
mod pal {
    use super::*;
    pub const FRAME: Color32 = rgb(0x00, 0x00, 0x00);
    pub const PANEL: Color32 = rgb(0xf3, 0xf3, 0xf1);
    pub const PANEL_EDGE: Color32 = rgb(0xd9, 0xd9, 0xd7);
    pub const DOT: Color32 = rgb(0xd2, 0xd2, 0xd0);
    pub const LINE: Color32 = rgb(0xc9, 0xc9, 0xc7);
    pub const INK: Color32 = rgb(0x1c, 0x1c, 0x1e);
    pub const INK_SOFT: Color32 = rgb(0x4a, 0x4a, 0x48);
    pub const LABEL: Color32 = rgb(0x7c, 0x7c, 0x7a);
    pub const BUTTON: Color32 = rgb(0xfb, 0xfb, 0xf9);
    pub const BUTTON_DOWN: Color32 = rgb(0xe9, 0xe9, 0xe7);
    pub const BORDER: Color32 = rgb(0xd3, 0xd3, 0xd1);
    pub const ORANGE: Color32 = rgb(0xfd, 0x69, 0x00);
    pub const LED_OFF: Color32 = rgb(0xda, 0xca, 0xbd);
    pub const TICK_OFF: Color32 = rgb(0xbd, 0xbd, 0xbb);
    pub const DISPLAY: Color32 = rgb(0x10, 0x0c, 0x0b);
    pub const RED: Color32 = rgb(0xff, 0x20, 0x14);
    pub const RED_DIM: Color32 = rgb(0x8e, 0x17, 0x13);
    pub const RED_OFF: Color32 = rgb(0x2d, 0x1a, 0x0b);
}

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
        .frame(egui::Frame::NONE.fill(pal::FRAME))
        .show(ctx, |ui| draw(ui, params, meters, setter));
}

// ------------------------------------------------------------------ Zeichenhilfen
fn sans(p: &Painter, s: &str, pos: Pos2, size: f32, c: Color32, a: Align2) -> Rect {
    p.text(pos, a, s, FontId::proportional(size), c)
}

fn mono(p: &Painter, s: &str, pos: Pos2, size: f32, c: Color32, a: Align2) -> Rect {
    p.text(pos, a, s, FontId::monospace(size), c)
}

fn line(p: &Painter, a: Pos2, b: Pos2, c: Color32, w: f32) {
    p.line_segment([a, b], Stroke::new(w, c));
}

fn polar(c: Pos2, r: f32, a: f32) -> Pos2 {
    pos2(c.x + r * a.cos(), c.y + r * a.sin())
}

/// Knopfwinkel −135° … +135° (0 = oben) als Bildschirmwinkel.
fn knob_angle(norm: f32) -> f32 {
    (-135.0 + 270.0 * norm) * PI / 180.0 - PI / 2.0
}

/// Abschnittsbeschriftung wie „01 LIMITER A“ beim COD-1.
fn section(p: &Painter, pos: Pos2, num: &str, title: &str) {
    sans(p, &format!("{num}   {title}"), pos, 11.0, pal::LABEL, Align2::LEFT_CENTER);
}

// ------------------------------------------------------------------ Bedienelemente
fn interact_param<P: Param>(ui: &mut egui::Ui, setter: &ParamSetter, param: &P, id: &str, r: Rect) {
    let resp = ui.interact(r, Id::new(id), Sense::click_and_drag());
    let fine = ui.input(|i| i.modifiers.shift);
    if resp.double_clicked() {
        setter.begin_set_parameter(param);
        setter.set_parameter_normalized(param, param.default_normalized_value());
        setter.end_set_parameter(param);
        return;
    }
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
            let step = (scroll / 50.0).clamp(-1.0, 1.0) * if fine { 0.004 } else { 0.02 };
            let v = (param.unmodulated_normalized_value() + step).clamp(0.0, 1.0);
            setter.begin_set_parameter(param);
            setter.set_parameter_normalized(param, v);
            setter.end_set_parameter(param);
        }
    }
}

/// Knopf im Stil des COD-1: weiße Kappe, orangener Zeiger, Skala mit Zahlen.
#[allow(clippy::too_many_arguments)]
fn knob<P: Param>(
    ui: &mut egui::Ui,
    setter: &ParamSetter,
    param: &P,
    id: &str,
    c: Pos2,
    r: f32,
    marks: &[(f32, &str)],
    ticks: usize,
    value_text: &str,
) {
    interact_param(ui, setter, param, id, Rect::from_center_size(c, vec2(2.0 * r + 40.0, 2.0 * r + 40.0)));
    let p = ui.painter();
    let norm = param.unmodulated_normalized_value();
    for k in 0..ticks {
        let t = k as f32 / (ticks - 1) as f32;
        let a = knob_angle(t);
        let lit = t <= norm + 1e-4;
        line(p, polar(c, r + 7.0, a), polar(c, r + 13.0, a), if lit { pal::ORANGE } else { pal::TICK_OFF }, 1.6);
    }
    for (t, lbl) in marks {
        mono(p, lbl, polar(c, r + 25.0, knob_angle(*t)), 10.5, pal::INK_SOFT, Align2::CENTER_CENTER);
    }
    // Kappe: Schatten, Fläche, Rand, innerer Ring
    p.circle_filled(c + vec2(0.0, 3.0), r, Color32::from_black_alpha(18));
    p.circle(c, r, pal::BUTTON, Stroke::new(1.0_f32, pal::BORDER));
    p.circle_stroke(c, r * 0.80, Stroke::new(1.0_f32, rgb(0xea, 0xea, 0xe8)));
    let a = knob_angle(norm);
    line(p, polar(c, r * 0.42, a), polar(c, r * 0.88, a), pal::ORANGE, 4.0);
    sans(p, value_text, pos2(c.x, c.y + r + 44.0), 13.0, pal::INK, Align2::CENTER_CENTER);
}

/// Kleiner Knopf mit Endbeschriftung.
fn knob_small<P: Param>(
    ui: &mut egui::Ui,
    setter: &ParamSetter,
    param: &P,
    id: &str,
    c: Pos2,
    ends: (&str, &str),
) {
    let r = 20.0;
    interact_param(ui, setter, param, id, Rect::from_center_size(c, vec2(2.0 * r + 30.0, 2.0 * r + 30.0)));
    let p = ui.painter();
    let norm = param.unmodulated_normalized_value();
    for k in 0..15 {
        let t = k as f32 / 14.0;
        let a = knob_angle(t);
        let lit = t <= norm + 1e-4;
        line(p, polar(c, r + 5.0, a), polar(c, r + 10.0, a), if lit { pal::ORANGE } else { pal::TICK_OFF }, 1.4);
    }
    let lo = polar(c, r + 14.0, knob_angle(0.0)) + vec2(-12.0, 6.0);
    let hi = polar(c, r + 14.0, knob_angle(1.0)) + vec2(12.0, 6.0);
    sans(p, ends.0, lo, 9.5, pal::INK_SOFT, Align2::CENTER_CENTER);
    sans(p, ends.1, hi, 9.5, pal::INK_SOFT, Align2::CENTER_CENTER);
    p.circle_filled(c + vec2(0.0, 2.0), r, Color32::from_black_alpha(18));
    p.circle(c, r, pal::BUTTON, Stroke::new(1.0_f32, pal::BORDER));
    let a = knob_angle(norm);
    line(p, polar(c, r * 0.35, a), polar(c, r * 0.85, a), pal::ORANGE, 2.6);
}

/// Taste wie beim COD-1 („bypass“, „limit in“): Beschriftung links, LED-Quadrat rechts oben.
fn button(ui: &mut egui::Ui, id: &str, r: Rect, label: &str, on: bool) -> bool {
    let resp = ui.interact(r, Id::new(id), Sense::click());
    let p = ui.painter();
    let face = if resp.is_pointer_button_down_on() {
        pal::BUTTON_DOWN
    } else if resp.hovered() {
        Color32::WHITE
    } else {
        pal::BUTTON
    };
    p.rect_filled(r.translate(vec2(0.0, 2.0)), 7.0, Color32::from_black_alpha(13));
    p.rect(r, 7.0, face, Stroke::new(1.0_f32, pal::BORDER), StrokeKind::Inside);
    let led = Rect::from_min_size(pos2(r.right() - 16.0, r.top() + 8.0), vec2(8.0, 8.0));
    p.rect_filled(led, 0.0, if on { pal::ORANGE } else { pal::LED_OFF });
    sans(p, label, pos2(r.left() + 14.0, r.center().y + 1.0), 13.0, pal::INK, Align2::LEFT_CENTER);
    resp.clicked()
}

fn set_enum<T: Enum + PartialEq + 'static>(setter: &ParamSetter, param: &EnumParam<T>, v: T) {
    setter.begin_set_parameter(param);
    setter.set_parameter(param, v);
    setter.end_set_parameter(param);
}

fn toggle(setter: &ParamSetter, param: &BoolParam) {
    setter.begin_set_parameter(param);
    setter.set_parameter(param, !param.value());
    setter.end_set_parameter(param);
}

// ------------------------------------------------------------------ VU-Meter
/// Echte VU-Teilung: Zeigerausschlag proportional zur Spannung, −20 … +3 VU.
fn vu_pos(db: f32) -> f32 {
    let lo = 0.1f32; // −20 dB
    let hi = 10f32.powf(3.0 / 20.0); // +3 dB
    ((10f32.powf(db / 20.0) - lo) / (hi - lo)).clamp(-0.03, 1.03)
}

#[allow(clippy::too_many_arguments)]
fn vu_meter(p: &Painter, d: Rect, value: f32, mode_label: &str, limit: bool, bypassed: bool, gr: f32) {
    p.rect_filled(d.translate(vec2(0.0, 2.0)), 9.0, Color32::from_black_alpha(20));
    p.rect_filled(d, 9.0, pal::DISPLAY);

    let face = Rect::from_min_max(d.min + vec2(12.0, 10.0), d.max - vec2(12.0, 28.0));
    let pc = p.with_clip_rect(face);
    let pivot = pos2(face.center().x, face.bottom() + face.height() * 0.55);
    let rr = face.height() * 1.25;
    let (a0, a1) = (-27f32.to_radians(), 27f32.to_radians());
    let ang = |db: f32| -PI / 2.0 + a0 + vu_pos(db) * (a1 - a0);

    // Skalenbogen und orangener Bereich über 0 VU
    let arc = |r: f32, from: f32, to: f32| -> Vec<Pos2> {
        (0..=64).map(|i| polar(pivot, r, from + (to - from) * i as f32 / 64.0)).collect()
    };
    pc.add(Shape::line(arc(rr, ang(-20.0), ang(3.0)), Stroke::new(1.2_f32, pal::RED_DIM)));
    pc.add(Shape::line(arc(rr + 2.5, ang(0.0), ang(3.0)), Stroke::new(3.0_f32, pal::ORANGE)));

    // Hauptteilung mit Zahlen
    let marks: [(f32, &str); 11] = [
        (-20.0, "20"),
        (-10.0, "10"),
        (-7.0, "7"),
        (-5.0, "5"),
        (-3.0, "3"),
        (-2.0, "2"),
        (-1.0, "1"),
        (0.0, "0"),
        (1.0, "1"),
        (2.0, "2"),
        (3.0, "3"),
    ];
    for (db, lbl) in marks {
        let a = ang(db);
        let major = db == -20.0 || db == 0.0 || db == 3.0;
        line(&pc, polar(pivot, rr, a), polar(pivot, rr + 7.0, a), pal::RED, if major { 1.6 } else { 1.0 });
        let col = if db >= 0.0 { pal::ORANGE } else { pal::RED };
        sans(&pc, lbl, polar(pivot, rr + 16.0, a), 11.0, col, Align2::CENTER_CENTER);
    }
    for db in [-15.0, -9.0, -8.0, -6.0, -4.0, -2.5, -1.5, -0.5, 0.5, 1.5, 2.5] {
        let a = ang(db);
        line(&pc, polar(pivot, rr, a), polar(pivot, rr + 3.5, a), pal::RED_DIM, 0.8);
    }
    sans(&pc, "−", polar(pivot, rr + 16.0, ang(-20.0) - 0.05), 13.0, pal::RED, Align2::CENTER_CENTER);
    sans(&pc, "+", polar(pivot, rr + 16.0, ang(3.0) + 0.05), 13.0, pal::ORANGE, Align2::CENTER_CENTER);

    // Beschriftung
    sans(&pc, "VU", pos2(face.center().x, face.top() + face.height() * 0.55), 22.0, pal::RED_DIM, Align2::CENTER_CENTER);
    sans(&pc, mode_label, pos2(face.center().x, face.top() + face.height() * 0.70), 9.0, pal::RED_DIM, Align2::CENTER_CENTER);

    // Zeiger mit Schein
    let na = -PI / 2.0 + a0 + vu_pos(value) * (a1 - a0);
    let tip = polar(pivot, rr + 6.0, na);
    pc.line_segment([pivot, tip], Stroke::new(4.0_f32, Color32::from_rgba_premultiplied(64, 8, 5, 64)));
    pc.line_segment([pivot, tip], Stroke::new(1.6_f32, rgb(0xff, 0x5a, 0x4e)));

    // Statusleiste unten (wie LIMIT beim COD-1)
    let y = d.bottom() - 15.0;
    let seg = |x: f32, on: bool| {
        p.rect_filled(Rect::from_center_size(pos2(x, y), vec2(14.0, 7.0)), 0.0, if on { pal::RED } else { pal::RED_OFF });
    };
    let lbl_col = |on: bool| if on { pal::RED } else { pal::RED_DIM };
    sans(p, "COMPRESS", pos2(d.left() + 16.0, y), 9.0, lbl_col(!limit && !bypassed), Align2::LEFT_CENTER);
    seg(d.left() + 84.0, !limit && !bypassed);
    sans(p, "LIMIT", pos2(d.left() + 104.0, y), 9.0, lbl_col(limit && !bypassed), Align2::LEFT_CENTER);
    seg(d.left() + 146.0, limit && !bypassed);
    sans(p, "BYPASS", pos2(d.left() + 166.0, y), 9.0, lbl_col(bypassed), Align2::LEFT_CENTER);
    seg(d.left() + 216.0, bypassed);
    mono(p, &format!("GR {gr:>4.1} dB"), pos2(d.right() - 16.0, y), 10.0, pal::RED, Align2::RIGHT_CENTER);
}

// ------------------------------------------------------------------ Gesamtbild
fn draw(ui: &mut egui::Ui, params: &Cla1Params, meters: &Meters, setter: &ParamSetter) {
    let w = WIDTH as f32;
    let h = HEIGHT as f32;
    let panel = Rect::from_min_max(pos2(8.0, 8.0), pos2(w - 8.0, h - 8.0));

    let gr = meters.gr_db.load().max(0.0);
    let light = meters.light.load().clamp(0.0, 1.0);
    let memory = meters.memory.load().clamp(0.0, 1.0);
    let out_db = meters.out_db.load();
    let auto_db = meters.auto_db.load();
    let bypassed = params.bypass.value();
    let mode = params.mode.value();
    let meter_mode = params.meter.value();
    let auto_on = params.auto_gain.value();

    let display = Rect::from_min_max(pos2(318.0, 94.0), pos2(682.0, 330.0));
    {
        let p = ui.painter();
        p.rect(panel, 14.0, pal::PANEL, Stroke::new(1.0_f32, pal::PANEL_EDGE), StrokeKind::Inside);

        // Punktraster in den Seitenfeldern
        let mut y = 92.0;
        while y < panel.bottom() - 10.0 {
            let mut x = 24.0;
            while x < panel.right() - 12.0 {
                if !(x > 304.0 && x < 696.0) {
                    p.circle_filled(pos2(x, y), 1.0, pal::DOT);
                }
                x += 14.0;
            }
            y += 14.0;
        }

        // Linien
        line(p, pos2(panel.left() + 14.0, 80.0), pos2(panel.right() - 14.0, 80.0), pal::LINE, 1.0);
        line(p, pos2(304.0, 80.0), pos2(304.0, panel.bottom() - 14.0), pal::LINE, 1.0);
        line(p, pos2(696.0, 80.0), pos2(696.0, panel.bottom() - 14.0), pal::LINE, 1.0);
        line(p, pos2(panel.left() + 14.0, 340.0), pos2(304.0, 340.0), pal::LINE, 1.0);
        line(p, pos2(696.0, 340.0), pos2(panel.right() - 14.0, 340.0), pal::LINE, 1.0);

        // Kopf
        sans(p, "thisismade", pos2(36.0, 40.0), 30.0, pal::INK, Align2::LEFT_CENTER);
        sans(p, "CLA-1 / OPTICAL LEVELING AMPLIFIER", pos2(37.0, 66.0), 10.5, pal::LABEL, Align2::LEFT_CENTER);
        let tag = Rect::from_min_size(pos2(262.0, 28.0), vec2(68.0, 20.0));
        p.rect_stroke(tag, 10.0, Stroke::new(1.2_f32, pal::ORANGE), StrokeKind::Inside);
        sans(p, "OPTO", tag.center(), 10.0, pal::ORANGE, Align2::CENTER_CENTER);

        // AUTO-GAIN-Anzeige (wie die rote Anzeige beim COD-1)
        let ro = Rect::from_min_size(pos2(666.0, 22.0), vec2(120.0, 36.0));
        p.rect_filled(ro, 6.0, pal::DISPLAY);
        let lit = auto_on && !bypassed;
        let txt = if lit { format!("{auto_db:+.1} dB") } else { "auto off".to_string() };
        sans(p, &txt, ro.center(), 15.0, if lit { pal::RED } else { pal::RED_DIM }, Align2::CENTER_CENTER);

        section(p, pos2(32.0, 98.0), "01", "GAIN  dB");
        section(p, pos2(712.0, 98.0), "02", "PEAK REDUCTION");
        section(p, pos2(32.0, 356.0), "03", "EMPHASIS");
        section(p, pos2(158.0, 356.0), "04", "MODE");
        section(p, pos2(322.0, 404.0), "05", "METER");
        section(p, pos2(712.0, 356.0), "06", "T4 CELL");
        section(p, pos2(856.0, 356.0), "07", "MIX  %");
        sans(p, "Shift = fein · Doppelklick = Grundwert", pos2(682.0, 404.0), 10.0, pal::LABEL, Align2::RIGHT_CENTER);

        // T4-Zelle als Lampe, leuchtet mit der Regelung
        let lc = pos2(748.0, 404.0);
        for i in 0..14 {
            let t = i as f32 / 14.0;
            let r = 30.0 * (1.0 - t) + 10.0;
            let a = (light * 0.16 * (0.3 + t)).clamp(0.0, 1.0);
            let pm = |c: f32| (c * a).round() as u8;
            p.circle_filled(lc, r, Color32::from_rgba_premultiplied(pm(253.0), pm(105.0), 0, pm(255.0)));
        }
        p.circle(lc, 11.0, pal::BUTTON, Stroke::new(1.0_f32, pal::BORDER));
        let core = if bypassed {
            pal::LED_OFF
        } else {
            Color32::from_rgb(253, (200.0 - 95.0 * light) as u8, (150.0 * (1.0 - light)) as u8)
        };
        p.circle_filled(lc, 6.5, core);
        sans(p, "memory", pos2(786.0, 396.0), 10.5, pal::LABEL, Align2::LEFT_CENTER);
        sans(p, &format!("{:.0} %", memory * 100.0), pos2(786.0, 413.0), 12.0, pal::INK, Align2::LEFT_CENTER);
    }

    // ---- VU-Meter
    let (needle, label) = match meter_mode {
        MeterMode::GainReduction => (-gr, "GAIN REDUCTION  dB"),
        MeterMode::Plus4 => (out_db + 18.0, "OUTPUT  +4 dBu = 0 VU"),
        MeterMode::Plus10 => (out_db + 12.0, "OUTPUT  +10 dBu = 0 VU"),
    };
    vu_meter(ui.painter(), display, needle, label, mode == Mode::Limit, bypassed, gr);

    // ---- Tasten
    let top = |x: f32, wd: f32| Rect::from_min_size(pos2(x, 22.0), vec2(wd, 36.0));
    if button(ui, "auto", top(530.0, 124.0), "auto gain", auto_on) {
        toggle(setter, &params.auto_gain);
    }
    if button(ui, "power", top(866.0, 112.0), "power", !bypassed) {
        toggle(setter, &params.bypass);
    }
    let mb = |i: usize| Rect::from_min_size(pos2(360.0 + i as f32 * 98.0, 350.0), vec2(86.0, 34.0));
    if button(ui, "m_gr", mb(0), "gr", meter_mode == MeterMode::GainReduction) {
        set_enum(setter, &params.meter, MeterMode::GainReduction);
    }
    if button(ui, "m_p4", mb(1), "+4", meter_mode == MeterMode::Plus4) {
        set_enum(setter, &params.meter, MeterMode::Plus4);
    }
    if button(ui, "m_p10", mb(2), "+10", meter_mode == MeterMode::Plus10) {
        set_enum(setter, &params.meter, MeterMode::Plus10);
    }
    let mr = |i: usize| Rect::from_min_size(pos2(158.0, 372.0 + i as f32 * 40.0), vec2(124.0, 32.0));
    if button(ui, "compress", mr(0), "compress", mode == Mode::Compress) {
        set_enum(setter, &params.mode, Mode::Compress);
    }
    if button(ui, "limit", mr(1), "limit", mode == Mode::Limit) {
        set_enum(setter, &params.mode, Mode::Limit);
    }

    // ---- Knöpfe
    let ky = 206.0;
    let gain_txt = format!("{:+.1} dB", Settings::gain_knob_to_db(params.gain.value() as f64));
    knob(
        ui,
        setter,
        &params.gain,
        "k_gain",
        pos2(160.0, ky),
        58.0,
        &[(0.0, "-10"), (0.25, "0"), (0.5, "10"), (0.75, "20"), (1.0, "30")],
        21,
        &gain_txt,
    );
    let pr_txt = format!("{:.0}", params.peak_reduction.value());
    knob(
        ui,
        setter,
        &params.peak_reduction,
        "k_peak",
        pos2(840.0, ky),
        58.0,
        &[(0.0, "0"), (0.2, "20"), (0.4, "40"), (0.6, "60"), (0.8, "80"), (1.0, "100")],
        21,
        &pr_txt,
    );
    knob_small(ui, setter, &params.emphasis, "k_emph", pos2(84.0, 408.0), ("flat", "hf"));
    knob_small(ui, setter, &params.mix, "k_mix", pos2(916.0, 408.0), ("dry", "wet"));
}
