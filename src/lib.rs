//! thisismade CLA-1 – optischer Leveling-Verstärker (VST3/CLAP, nih-plug).

use cla1_dsp::{Leveler, Settings};
use nih_plug::prelude::*;
use nih_plug_egui::EguiState;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

pub mod editor;

/// f32 als Atomic (Bits in einem AtomicU32) – für die Anzeige zwischen Audio und GUI.
#[derive(Default)]
pub struct AtomicF32(AtomicU32);

impl AtomicF32 {
    pub fn new(v: f32) -> Self {
        Self(AtomicU32::new(v.to_bits()))
    }
    #[inline]
    pub fn load(&self) -> f32 {
        f32::from_bits(self.0.load(Ordering::Relaxed))
    }
    #[inline]
    pub fn store(&self, v: f32) {
        self.0.store(v.to_bits(), Ordering::Relaxed)
    }
}

/// Messwerte für die Anzeige.
pub struct Meters {
    /// Pegelreduktion in dB (≥ 0), mit VU-Ballistik wie das Zeigerinstrument
    pub gr_db: AtomicF32,
    /// Ausgangspegel (VU-Ballistik, sinuskalibriert) in dBFS
    pub out_db: AtomicF32,
    /// Eingangspegel (VU-artig) in dBFS
    pub in_db: AtomicF32,
    /// Helligkeit der Zelle 0…1
    pub light: AtomicF32,
    /// Gedächtnis der Zelle 0…1
    pub memory: AtomicF32,
    /// aktuelle AUTO-GAIN-Anhebung in dB
    pub auto_db: AtomicF32,
}

impl Default for Meters {
    fn default() -> Self {
        Self {
            gr_db: AtomicF32::new(0.0),
            out_db: AtomicF32::new(-100.0),
            in_db: AtomicF32::new(-100.0),
            light: AtomicF32::new(0.0),
            memory: AtomicF32::new(0.0),
            auto_db: AtomicF32::new(0.0),
        }
    }
}

#[derive(Enum, Debug, PartialEq, Eq, Clone, Copy)]
pub enum Mode {
    #[id = "compress"]
    #[name = "Compress"]
    Compress,
    #[id = "limit"]
    #[name = "Limit"]
    Limit,
}

#[derive(Enum, Debug, PartialEq, Eq, Clone, Copy)]
pub enum MeterMode {
    #[id = "gr"]
    #[name = "Gain Reduction"]
    GainReduction,
    #[id = "plus4"]
    #[name = "Output +4"]
    Plus4,
    #[id = "plus10"]
    #[name = "Output +10"]
    Plus10,
}

#[derive(Enum, Debug, PartialEq, Eq, Clone, Copy)]
pub enum Oversampling {
    #[id = "1x"]
    #[name = "1x"]
    X1,
    #[id = "2x"]
    #[name = "2x"]
    X2,
    #[id = "4x"]
    #[name = "4x"]
    X4,
}

impl Oversampling {
    pub fn factor(self) -> usize {
        match self {
            Oversampling::X1 => 1,
            Oversampling::X2 => 2,
            Oversampling::X4 => 4,
        }
    }
}

#[derive(Params)]
pub struct Cla1Params {
    #[persist = "editor-state"]
    pub editor_state: Arc<EguiState>,

    #[id = "peak"]
    pub peak_reduction: FloatParam,
    #[id = "gain"]
    pub gain: FloatParam,
    #[id = "mode"]
    pub mode: EnumParam<Mode>,
    #[id = "emph"]
    pub emphasis: FloatParam,
    #[id = "mix"]
    pub mix: FloatParam,
    #[id = "meter"]
    pub meter: EnumParam<MeterMode>,
    #[id = "auto"]
    pub auto_gain: BoolParam,
    #[id = "os"]
    pub oversampling: EnumParam<Oversampling>,
    #[id = "bypass"]
    pub bypass: BoolParam,
}

impl Default for Cla1Params {
    fn default() -> Self {
        Self {
            editor_state: editor::default_state(),
            peak_reduction: FloatParam::new(
                "Peak Reduction",
                40.0,
                FloatRange::Linear { min: 0.0, max: 100.0 },
            )
            .with_smoother(SmoothingStyle::Linear(30.0))
            .with_step_size(0.1),
            gain: FloatParam::new("Gain", 25.0, FloatRange::Linear { min: 0.0, max: 100.0 })
                .with_smoother(SmoothingStyle::Linear(30.0))
                .with_step_size(0.1)
                .with_value_to_string(Arc::new(|v| {
                    format!("{:+.1} dB", Settings::gain_knob_to_db(v as f64))
                }))
                .with_string_to_value(Arc::new(|s| {
                    let t = s.trim().trim_end_matches("dB").trim();
                    t.parse::<f64>().ok().map(|db| ((db + 10.0) / 0.4).clamp(0.0, 100.0) as f32)
                })),
            mode: EnumParam::new("Mode", Mode::Compress),
            emphasis: FloatParam::new("Emphasis", 0.0, FloatRange::Linear { min: 0.0, max: 100.0 })
                .with_smoother(SmoothingStyle::Linear(30.0))
                .with_step_size(0.1),
            mix: FloatParam::new("Mix", 100.0, FloatRange::Linear { min: 0.0, max: 100.0 })
                .with_smoother(SmoothingStyle::Linear(30.0))
                .with_unit(" %")
                .with_step_size(0.1),
            meter: EnumParam::new("Meter", MeterMode::GainReduction).non_automatable(),
            auto_gain: BoolParam::new("Auto Gain", false),
            oversampling: EnumParam::new("Oversampling", Oversampling::X1).non_automatable(),
            bypass: BoolParam::new("Bypass", false).make_bypass(),
        }
    }
}

pub struct Cla1 {
    params: Arc<Cla1Params>,
    meters: Arc<Meters>,
    leveler: Leveler,
    /// 0 = aktiv, 1 = gebypasst (weich überblendet)
    bypass_mix: f32,
    bypass_step: f32,
    /// VU-Ballistik: zwei Einpol-Glieder (τ = 45 ms) ≈ 300 ms bis 99 %, kritisch gedämpft
    vu_coef: f32,
    vu_in: [[f32; 2]; 2],
    vu_out: [[f32; 2]; 2],
    vu_gr: [f32; 2],
}

/// Sinus-Kalibrierung eines mittelwertbildenden VU-Meters (Mittelwert → Effektivwert).
const VU_SINE_CAL: f32 = 1.110_720_7;

#[inline]
fn vu_step(state: &mut [f32; 2], x: f32, a: f32) {
    let x = if x.is_finite() { x } else { 0.0 };
    state[0] += (x - state[0]) * a;
    state[1] += (state[0] - state[1]) * a;
}

impl Default for Cla1 {
    fn default() -> Self {
        Self {
            params: Arc::new(Cla1Params::default()),
            meters: Arc::new(Meters::default()),
            leveler: Leveler::new(48000.0),
            bypass_mix: 0.0,
            bypass_step: 1.0 / 960.0,
            vu_coef: 0.0,
            vu_in: [[0.0; 2]; 2],
            vu_out: [[0.0; 2]; 2],
            vu_gr: [0.0; 2],
        }
    }
}

impl Plugin for Cla1 {
    const NAME: &'static str = "thisismade CLA-1";
    const VENDOR: &'static str = "thisismade";
    const URL: &'static str = "https://github.com/zc7ryr6ms4-eng/thisismade-CLA-1";
    const EMAIL: &'static str = "359810367+zc7ryr6ms4-eng@users.noreply.github.com";
    const VERSION: &'static str = env!("CARGO_PKG_VERSION");

    const AUDIO_IO_LAYOUTS: &'static [AudioIOLayout] = &[
        AudioIOLayout {
            main_input_channels: NonZeroU32::new(2),
            main_output_channels: NonZeroU32::new(2),
            ..AudioIOLayout::const_default()
        },
        AudioIOLayout {
            main_input_channels: NonZeroU32::new(1),
            main_output_channels: NonZeroU32::new(1),
            ..AudioIOLayout::const_default()
        },
    ];

    const SAMPLE_ACCURATE_AUTOMATION: bool = false;

    type SysExMessage = ();
    type BackgroundTask = ();

    fn params(&self) -> Arc<dyn Params> {
        self.params.clone()
    }

    fn editor(&mut self, _async_executor: AsyncExecutor<Self>) -> Option<Box<dyn Editor>> {
        editor::create(self.params.clone(), self.meters.clone())
    }

    fn initialize(
        &mut self,
        _audio_io_layout: &AudioIOLayout,
        buffer_config: &BufferConfig,
        context: &mut impl InitContext<Self>,
    ) -> bool {
        let fs = buffer_config.sample_rate;
        self.leveler.set_sample_rate(fs as f64);
        self.leveler.set_oversampling(self.params.oversampling.value().factor());
        self.leveler.reset();
        context.set_latency_samples(self.leveler.latency() as u32);
        // Bypass in 20 ms überblenden; VU: τ = 45 ms je Stufe
        self.bypass_step = 1.0 / (0.020 * fs);
        self.vu_coef = 1.0 - (-1.0 / (0.045 * fs)).exp();
        true
    }

    fn reset(&mut self) {
        self.leveler.reset();
        self.vu_in = [[0.0; 2]; 2];
        self.vu_out = [[0.0; 2]; 2];
        self.vu_gr = [0.0; 2];
        self.bypass_mix = if self.params.bypass.value() { 1.0 } else { 0.0 };
    }

    fn process(
        &mut self,
        buffer: &mut Buffer,
        _aux: &mut AuxiliaryBuffers,
        context: &mut impl ProcessContext<Self>,
    ) -> ProcessStatus {
        // Oversampling umschalten (alloziert nicht) und neue Latenz melden
        let os = self.params.oversampling.value().factor();
        if os != self.leveler.oversampling() {
            self.leveler.set_oversampling(os);
            context.set_latency_samples(self.leveler.latency() as u32);
        }
        let p = &self.params;
        let limit_target = if p.mode.value() == Mode::Limit { 1.0 } else { 0.0 };
        let bypass_target = if p.bypass.value() { 1.0f32 } else { 0.0 };
        let auto_gain = if p.auto_gain.value() { 1.0 } else { 0.0 };

        for mut frame in buffer.iter_samples() {
            let nch = frame.len().min(2);
            let mut dry = [0.0f32; 2];
            let mut wet = [0.0f32; 2];
            for ch in 0..nch {
                let v = frame.get_mut(ch).map(|s| *s).unwrap_or(0.0);
                dry[ch] = v;
                wet[ch] = v;
            }

            let s = Settings {
                peak_reduction: p.peak_reduction.smoothed.next() as f64,
                gain_db: Settings::gain_knob_to_db(p.gain.smoothed.next() as f64),
                limit: limit_target,
                emphasis: p.emphasis.smoothed.next() as f64,
                mix: p.mix.smoothed.next() as f64 / 100.0,
                auto_gain,
            };
            // trockenes Signal kommt latenzausgeglichen zurück (phasengleicher Bypass)
            self.leveler.process_frame_with_dry(&mut wet[..nch], &s, &mut dry[..nch]);

            // weicher Bypass
            if self.bypass_mix < bypass_target {
                self.bypass_mix = (self.bypass_mix + self.bypass_step).min(1.0);
            } else if self.bypass_mix > bypass_target {
                self.bypass_mix = (self.bypass_mix - self.bypass_step).max(0.0);
            }
            let b = self.bypass_mix;

            let a = self.vu_coef;
            for ch in 0..nch {
                let out = wet[ch] + (dry[ch] - wet[ch]) * b;
                if let Some(smp) = frame.get_mut(ch) {
                    *smp = out;
                }
                // VU je Kanal (mittelwertbildend), angezeigt wird der lautere Kanal
                vu_step(&mut self.vu_in[ch], dry[ch].abs() * VU_SINE_CAL, a);
                vu_step(&mut self.vu_out[ch], out.abs() * VU_SINE_CAL, a);
            }
            let gr_now = self.leveler.gain_reduction_db() as f32 * (1.0 - b);
            vu_step(&mut self.vu_gr, gr_now, a);
        }

        if self.params.editor_state.is_open() {
            let m = &self.meters;
            m.gr_db.store(self.vu_gr[1]);
            let vin = self.vu_in[0][1].max(self.vu_in[1][1]);
            let vout = self.vu_out[0][1].max(self.vu_out[1][1]);
            m.in_db.store(20.0 * vin.max(1e-6).log10());
            m.out_db.store(20.0 * vout.max(1e-6).log10());
            m.light.store(self.leveler.cell_light() as f32 * (1.0 - self.bypass_mix));
            m.memory.store(self.leveler.memory() as f32);
            m.auto_db.store(self.leveler.auto_gain_db() as f32);
        }

        ProcessStatus::Normal
    }
}

impl ClapPlugin for Cla1 {
    const CLAP_ID: &'static str = "io.github.thisismade.cla1";
    const CLAP_DESCRIPTION: Option<&'static str> = Some("Optischer Leveling-Verstärker");
    const CLAP_MANUAL_URL: Option<&'static str> = Some(Self::URL);
    const CLAP_SUPPORT_URL: Option<&'static str> = None;
    const CLAP_FEATURES: &'static [ClapFeature] = &[
        ClapFeature::AudioEffect,
        ClapFeature::Compressor,
        ClapFeature::Limiter,
        ClapFeature::Stereo,
        ClapFeature::Mono,
    ];
}

impl Vst3Plugin for Cla1 {
    const VST3_CLASS_ID: [u8; 16] = *b"thisismadeCLA-1!";
    const VST3_SUBCATEGORIES: &'static [Vst3SubCategory] =
        &[Vst3SubCategory::Fx, Vst3SubCategory::Dynamics];
}

nih_export_clap!(Cla1);
nih_export_vst3!(Cla1);
