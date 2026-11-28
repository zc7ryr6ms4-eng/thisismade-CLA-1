//! thisismade CLA-1 – Audio-Kern eines optischen Leveling-Verstärkers.
//!
//! Signalfluss (pro Abtastwert, Stereo verlinkt):
//!
//! ```text
//! x ──► Dämpfungsglied (g) ──► y ──► Röhrenstufe (Make-up + weiche Sättigung) ──► Mix ──► out
//!                              │
//!                              └─► Sidechain (Rückkopplung): HF-Emphasis ─► Gleichrichter
//!                                  ─► Leuchtfolie (EL) ─► Fotowiderstand (Zelle) ─► g
//! ```
//!
//! * Die Regelung arbeitet wie beim klassischen Opto-Leveler **rückgekoppelt**: Die Sidechain
//!   sieht das bereits gedämpfte Signal. Daraus ergibt sich die typisch weiche Kennlinie.
//! * Die T4-Zelle hat ~10 ms Attack und eine **zweistufige Release**: ca. 50 % der Regelung
//!   lösen sich in ~60 ms, der Rest in 1–15 s – umso länger, je länger *und* stärker vorher
//!   geregelt wurde (Gedächtnis der Zelle). Maximal ~40 dB Regelung.
//! * COMPRESS ≈ 3:1, LIMIT ≈ 20:1 („∞“), beide mit sehr weichem Knie; die Ratio hängt wie beim
//!   Original etwas von Pegel, Frequenz und PEAK REDUCTION ab.
//! * Sidechain frequenzabhängig: Tiefbass (< ~30 Hz) steuert kaum, optional HF-Emphasis (R37).
//! * GAIN liegt hinter der Regelung und ändert die Kompression nicht.
//! * Röhrenstufe (2./3. Harmonische, ADAA gegen Aliasing) und Ausgangsübertrager (leichte
//!   Kernsättigung im Bass). Kalibrierung: 0 VU (+4 dBu) = −18 dBFS → Klirr bei +10 dBm ≈ 0,3 %.

#![forbid(unsafe_code)]

pub mod oversampling;
use oversampling::Oversampler;

/// Längste Latenz (4×) + Reserve für die Dry-Verzögerung.
const MAX_DELAY: usize = 64;

/// Höchstzahl der Kanäle.
pub const MAX_CH: usize = 2;

/// Bezugspegel der Sidechain (‑20 dBFS) – hier setzt bei PEAK REDUCTION 50 die Regelung ein.
const SC_REF: f64 = 0.1;
/// Exponent der Leuchtfolie: Verhältnis ≈ n + 1.
const N_COMPRESS: f64 = 2.9; // in der Rückkopplung ≈ 3:1 im üblichen Arbeitsbereich
const N_LIMIT: f64 = 19.0; // ≈ 20:1 – praktisch „unendlich“ wie beim Original
/// Obergrenze der Zellen-Leitfähigkeit: max. 40 dB Regelung (wie das Original).
const C_MAX: f64 = 99.0;
/// Ausgangsübertrager: Stärke und Einsatz der Kernsättigung im Bass.
const XFMR_K: f64 = 0.15;
const XFMR_S: f64 = 0.8;

#[inline]
pub fn db_to_lin(db: f64) -> f64 {
    10f64.powf(db / 20.0)
}

#[inline]
pub fn lin_to_db(x: f64) -> f64 {
    20.0 * x.max(1e-12).log10()
}

/// Koeffizient eines Einpol-Glätters für die Zeitkonstante `tau` (Sekunden).
#[inline]
fn coef(tau: f64, fs: f64) -> f64 {
    1.0 - (-1.0 / (tau * fs)).exp()
}

/// Einstellungen. Alle Werte dürfen pro Abtastwert geändert werden (sie sind im Plugin geglättet).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    /// PEAK REDUCTION 0–100.
    pub peak_reduction: f64,
    /// Ausgangsverstärkung (GAIN) in dB.
    pub gain_db: f64,
    /// 0 = COMPRESS, 1 = LIMIT (Zwischenwerte werden beim Umschalten durchlaufen).
    pub limit: f64,
    /// HF-Emphasis der Sidechain 0–100 (0 = flach, 100 = +12 dB oberhalb ~1,5 kHz).
    pub emphasis: f64,
    /// Trocken/Nass 0–1.
    pub mix: f64,
    /// AUTO GAIN 0 = aus, 1 = an: gleicht die mittlere Pegelreduktion langsam (τ ≈ 1,5 s) aus.
    pub auto_gain: f64,
}

impl Default for Settings {
    fn default() -> Self {
        Self { peak_reduction: 40.0, gain_db: 0.0, limit: 0.0, emphasis: 0.0, mix: 1.0, auto_gain: 0.0 }
    }
}

impl Settings {
    /// GAIN-Regler 0–100 → dB (‑10 … +30 dB, 25 = 0 dB).
    pub fn gain_knob_to_db(knob: f64) -> f64 {
        knob.clamp(0.0, 100.0) * 0.4 - 10.0
    }

    /// PEAK REDUCTION 0–100 → Sidechain-Verstärkung (linear). 0 schaltet die Regelung ab.
    pub fn sidechain_gain(pr: f64) -> f64 {
        let pr = pr.clamp(0.0, 100.0);
        if pr < 0.05 {
            0.0
        } else {
            // ‑30 … +20 dB; unterhalb von 5 sanft auf null blenden
            db_to_lin(pr * 0.5 - 30.0) * (pr / 5.0).min(1.0)
        }
    }
}

/// Weiche, leicht asymmetrische Röhrensättigung f(v) = tanh(v + b) − tanh(b), normiert auf
/// Steigung 1 im Ursprung. Mit ADAA 1. Ordnung gegen Aliasing.
#[derive(Clone, Copy, Debug, Default)]
struct Tube {
    x1: f64,
    f1: f64,
}

const TUBE_BIAS: f64 = 0.12;
/// Eingangsskalierung: 0 dBFS ≈ leichte Sättigung (~1 % Klirr), darunter praktisch linear.
const TUBE_DRIVE: f64 = 0.15;

impl Tube {
    #[inline]
    fn norm() -> f64 {
        let t = TUBE_BIAS.tanh();
        1.0 - t * t
    }

    /// Stammfunktion von tanh(v+b) − tanh(b): ln cosh(v+b) − v·tanh(b)
    #[inline]
    fn antideriv(v: f64) -> f64 {
        let a = (v + TUBE_BIAS).abs();
        // numerisch stabil: ln cosh a = a + ln(1 + e^(-2a)) − ln 2
        a + (-2.0 * a).exp().ln_1p() - std::f64::consts::LN_2 - v * TUBE_BIAS.tanh()
    }

    #[inline]
    fn shape(v: f64) -> f64 {
        (v + TUBE_BIAS).tanh() - TUBE_BIAS.tanh()
    }

    /// ADAA nur auf den nichtlinearen Rest r(v) = f(v)/f'(0) − v: der lineare Anteil bleibt
    /// unverzögert und ungefiltert (kein Höhenverlust, keine Phasenverschiebung gegenüber Dry).
    #[inline]
    fn process(&mut self, x: f64) -> f64 {
        let v = x * TUBE_DRIVE;
        let k = 1.0 / Self::norm();
        let fr = k * Self::antideriv(v) - 0.5 * v * v;
        let d = v - self.x1;
        let r = if d.abs() > 1e-6 {
            (fr - self.f1) / d
        } else {
            let m = 0.5 * (v + self.x1);
            k * Self::shape(m) - m
        };
        self.x1 = v;
        self.f1 = fr;
        (v + r) / TUBE_DRIVE
    }
}

/// Der komplette Leveler.
#[derive(Clone, Debug)]
pub struct Leveler {
    fs: f64,
    // Koeffizienten
    a_el_att: f64,
    a_el_rel: f64,
    a_cell_att: f64,
    a_fast_rel: f64,
    a_mem_up: f64,
    a_mem_down: f64,
    a_mode: f64,
    a_auto: f64,
    hp_a: f64,
    lf_a: f64,
    xf_a: f64,
    dc_r: f64,
    // Zustand
    g: f64,         // aktuelle Dämpfung (linear, ≤ 1)
    el: f64,        // Leuchtfolie (Hüllkurve)
    c_fast: f64,    // schneller Teil der Zelle
    c_slow: f64,    // langsamer Teil der Zelle
    memory: f64,    // 0…1, wie lange/stark geregelt wurde
    n: f64,         // geglätteter Exponent (COMPRESS↔LIMIT)
    auto_db: f64,   // AUTO GAIN: mittlere Pegelreduktion in dB (geglättet)
    auto_on: f64,   // geglätteter Schalter
    hp_x1: [f64; MAX_CH],
    hp_y1: [f64; MAX_CH],
    lf_x1: [f64; MAX_CH],
    lf_y1: [f64; MAX_CH],
    flux: [f64; MAX_CH],
    tube: [Tube; MAX_CH],
    os: [Oversampler; MAX_CH],
    xf_a_os: [f64; 3], // Übertrager-Koeffizient für 1×, 2×, 4×
    dry_buf: [[f64; MAX_DELAY]; MAX_CH],
    dry_pos: usize,
    latency: usize,
    dc_x1: [f64; MAX_CH],
    dc_y1: [f64; MAX_CH],
}

impl Leveler {
    pub fn new(sample_rate: f64) -> Self {
        let mut s = Self {
            fs: 48000.0,
            a_el_att: 0.0,
            a_el_rel: 0.0,
            a_cell_att: 0.0,
            a_fast_rel: 0.0,
            a_mem_up: 0.0,
            a_mem_down: 0.0,
            a_mode: 0.0,
            a_auto: 0.0,
            hp_a: 0.0,
            lf_a: 0.0,
            xf_a: 0.0,
            dc_r: 0.0,
            g: 1.0,
            el: 0.0,
            c_fast: 0.0,
            c_slow: 0.0,
            memory: 0.0,
            n: N_COMPRESS,
            auto_db: 0.0,
            auto_on: 0.0,
            hp_x1: [0.0; MAX_CH],
            hp_y1: [0.0; MAX_CH],
            lf_x1: [0.0; MAX_CH],
            lf_y1: [0.0; MAX_CH],
            flux: [0.0; MAX_CH],
            tube: [Tube::default(); MAX_CH],
            os: [Oversampler::new(), Oversampler::new()],
            xf_a_os: [0.0; 3],
            dry_buf: [[0.0; MAX_DELAY]; MAX_CH],
            dry_pos: 0,
            latency: 0,
            dc_x1: [0.0; MAX_CH],
            dc_y1: [0.0; MAX_CH],
        };
        s.set_sample_rate(sample_rate);
        s
    }

    pub fn set_sample_rate(&mut self, fs: f64) {
        let fs = fs.max(8000.0);
        self.fs = fs;
        self.a_el_att = coef(0.0005, fs); // Leuchtfolie: sehr schnell
        self.a_el_rel = coef(0.005, fs);
        self.a_cell_att = coef(0.030, fs); // Zelle: wirksam ~10 ms Attack (Ziel liegt wegen der Rückkopplung höher)
        self.a_fast_rel = coef(0.020, fs); // erste Stufe: ~50 % der Regelung in ~60 ms
        self.a_mem_up = coef(3.0, fs);
        self.a_mem_down = coef(10.0, fs);
        self.a_mode = coef(0.030, fs);
        self.a_auto = coef(1.5, fs);
        // Einpol-Hochpass ~1,5 kHz für die HF-Emphasis
        let w = 2.0 * std::f64::consts::PI * 1500.0 / fs;
        self.hp_a = 1.0 / (1.0 + w);
        // Sidechain-Kopplung: Hochpass ~30 Hz (Tiefbass steuert kaum)
        self.lf_a = 1.0 / (1.0 + 2.0 * std::f64::consts::PI * 30.0 / fs);
        // Übertrager: magnetischer Fluss ≈ Tiefpass ~25 Hz des Signals
        let tau = 1.0 / (2.0 * std::f64::consts::PI * 25.0);
        self.xf_a_os = [coef(tau, fs), coef(tau, 2.0 * fs), coef(tau, 4.0 * fs)];
        self.xf_a = self.xf_a_os[Self::os_index(self.os[0].factor())];
        // DC-Blocker ~5 Hz
        self.dc_r = 1.0 - 2.0 * std::f64::consts::PI * 5.0 / fs;
    }

    pub fn sample_rate(&self) -> f64 {
        self.fs
    }

    pub fn reset(&mut self) {
        let fs = self.fs;
        let factor = self.os[0].factor();
        *self = Self::new(fs);
        self.set_oversampling(factor);
    }

    fn os_index(factor: usize) -> usize {
        match factor {
            1 => 0,
            2 => 1,
            _ => 2,
        }
    }

    /// Oversampling 1×, 2× oder 4× für Röhrenstufe und Übertrager. Leert deren Puffer
    /// (nicht im Audio-Thread aufrufen, wenn Knackfreiheit wichtig ist – alloziert aber nicht).
    pub fn set_oversampling(&mut self, factor: usize) {
        for o in &mut self.os {
            o.set_factor(factor);
        }
        let f = self.os[0].factor();
        self.xf_a = self.xf_a_os[Self::os_index(f)];
        self.latency = self.os[0].latency();
        self.flux = [0.0; MAX_CH];
        self.tube = [Tube::default(); MAX_CH];
        self.dry_buf = [[0.0; MAX_DELAY]; MAX_CH];
        self.dry_pos = 0;
    }

    pub fn oversampling(&self) -> usize {
        self.os[0].factor()
    }

    /// Latenz in Abtastwerten (durch das Oversampling).
    pub fn latency(&self) -> usize {
        self.latency
    }

    /// Aktuelle Pegelreduktion in dB (≥ 0).
    pub fn gain_reduction_db(&self) -> f64 {
        -lin_to_db(self.g)
    }

    /// Helligkeit der Zelle 0…1 (für die Anzeige).
    pub fn cell_light(&self) -> f64 {
        let c = (1.0 + self.c_fast) * (1.0 + self.c_slow) - 1.0;
        (c / (1.0 + c)).clamp(0.0, 1.0)
    }

    /// Aktuelle AUTO-GAIN-Anhebung in dB (für die Anzeige).
    pub fn auto_gain_db(&self) -> f64 {
        self.auto_db * self.auto_on
    }

    /// Gedächtnis der Zelle 0…1 (für die Anzeige).
    pub fn memory(&self) -> f64 {
        self.memory
    }

    /// Ein Schritt eines Zellen-Teils im logarithmischen Bereich (ln(1+c) ≈ Regelung in Neper) – so löst die Zelle auch nach sehr starker Regelung in
    /// endlicher Zeit, und die Release verläuft in dB gleichmäßig.
    #[inline]
    fn cell_step(c: f64, target: f64, a_att: f64, a_rel: f64) -> f64 {
        let l = c.ln_1p();
        let lt = target.ln_1p();
        let a = if lt > l { a_att } else { a_rel };
        let next = (l + (lt - l) * a).exp_m1();
        if next < 1e-15 { 0.0 } else { next }
    }

    /// Verarbeitet einen Frame (1 oder 2 Kanäle) in place.
    #[inline]
    pub fn process_frame(&mut self, frame: &mut [f32], s: &Settings) {
        let mut dry = [0.0f32; MAX_CH];
        self.process_frame_with_dry(frame, s, &mut dry);
    }

    /// Wie `process_frame`, liefert zusätzlich das um die Latenz verzögerte Eingangssignal
    /// (für einen phasengleichen Bypass im Plugin).
    #[inline]
    pub fn process_frame_with_dry(&mut self, frame: &mut [f32], s: &Settings, dry_out: &mut [f32]) {
        let nch = frame.len().min(MAX_CH);
        if nch == 0 {
            return;
        }
        let sc_gain = Settings::sidechain_gain(s.peak_reduction);
        let emph = s.emphasis.clamp(0.0, 100.0) / 100.0 * 3.0; // bis +12 dB
        // AUTO GAIN: langsam gemittelte Pegelreduktion zurückgeben (vor der Röhre, wie Make-up)
        self.auto_db += (self.gain_reduction_db() - self.auto_db) * self.a_auto;
        self.auto_on += (s.auto_gain.clamp(0.0, 1.0) - self.auto_on) * self.a_mode;
        let makeup = db_to_lin(s.gain_db + self.auto_db * self.auto_on);
        let mix = s.mix.clamp(0.0, 1.0);
        let n_target = N_COMPRESS + (N_LIMIT - N_COMPRESS) * s.limit.clamp(0.0, 1.0);
        self.n += (n_target - self.n) * self.a_mode;

        // 1) Dämpfen mit dem aktuellen g, Sidechain aus dem gedämpften Signal (Rückkopplung)
        let mut y = [0.0f64; MAX_CH];
        let mut det = 0.0f64;
        for ch in 0..nch {
            let x = frame[ch] as f64;
            let x = if x.is_finite() { x } else { 0.0 }; // NaN/Inf dürfen keinen Zustand vergiften
            y[ch] = x * self.g;
            // Kopplung: Tiefbass raus
            let mut lf = self.lf_a * (self.lf_y1[ch] + y[ch] - self.lf_x1[ch]);
            if lf.abs() < 1e-30 {
                lf = 0.0;
            }
            self.lf_x1[ch] = y[ch];
            self.lf_y1[ch] = lf;
            // HF-Emphasis (R37): s + e·HP(s)
            let mut hp = self.hp_a * (self.hp_y1[ch] + lf - self.hp_x1[ch]);
            if hp.abs() < 1e-30 {
                hp = 0.0;
            }
            self.hp_x1[ch] = lf;
            self.hp_y1[ch] = hp;
            det = det.max((lf + emph * hp).abs());
        }

        // 2) Leuchtfolie (Spitzenwert-Hüllkurve des Vollweg-gleichgerichteten Signals)
        let drive = det * sc_gain;
        let a = if drive > self.el { self.a_el_att } else { self.a_el_rel };
        self.el += (drive - self.el) * a;
        if self.el < 1e-30 {
            self.el = 0.0;
        }

        // 3) Licht → Fotozelle (zweistufig, programmabhängig)
        let light = ((self.el / SC_REF).powf(self.n)).min(C_MAX);
        // Zwei Teilzellen, jede trägt die Hälfte der Regelung in dB: (1+c_f)(1+c_s) = 1+light
        let half = (1.0 + light).sqrt() - 1.0;
        // τ = 0,25 … 3 s (volle Release ≈ 1–15 s); 1/(τ·fs) statt exp() spart Rechenzeit
        let a_slow_rel = 1.0 / ((0.25 + 2.75 * self.memory) * self.fs);
        // Hysterese: „loslassen“ erst, wenn das Licht > ~1 dB unter der Zelle liegt
        let releasing = half.ln_1p() < self.c_slow.ln_1p() - 0.115;
        self.c_fast = Self::cell_step(self.c_fast, half, self.a_cell_att, self.a_fast_rel);
        self.c_slow = Self::cell_step(self.c_slow, half, self.a_cell_att, a_slow_rel);
        let c = (1.0 + self.c_fast) * (1.0 + self.c_slow) - 1.0;

        // Gedächtnis: wächst, solange deutlich geregelt wird (> ~1 dB) – bis zu einem Wert, der
        // von der Stärke abhängt (≈ 10 dB → voll); klingt beim Loslassen langsam ab
        let depth = (c / 2.2).min(1.0);
        if c > 0.12 && !releasing && depth > self.memory {
            self.memory += (depth - self.memory) * self.a_mem_up;
        } else if releasing || c <= 0.12 {
            self.memory -= self.memory * self.a_mem_down;
        }

        // 4) Fotowiderstand im Spannungsteiler → neue Dämpfung für den nächsten Abtastwert
        self.g = 1.0 / (1.0 + c);
        if !self.g.is_finite() {
            self.reset();
        }

        // 5) Röhrenstufe + Übertrager (optional überabgetastet), DC-Blocker, Mix
        let lat = self.latency;
        let xf_a = self.xf_a;
        let wp = self.dry_pos;
        let rp = (wp + MAX_DELAY - lat) % MAX_DELAY;
        self.dry_pos = (wp + 1) % MAX_DELAY;
        for ch in 0..nch {
            let tube = &mut self.tube[ch];
            let flux = &mut self.flux[ch];
            let mut stage = |u: f64| {
                let t = tube.process(u);
                *flux += (t - *flux) * xf_a;
                if flux.abs() < 1e-30 {
                    *flux = 0.0;
                }
                let f = *flux;
                t - XFMR_K * (f - (f * XFMR_S).tanh() / XFMR_S)
            };
            let v = self.os[ch].process(y[ch] * makeup, &mut stage);
            let dc = v - self.dc_x1[ch] + self.dc_r * self.dc_y1[ch];
            self.dc_x1[ch] = v;
            self.dc_y1[ch] = if dc.abs() < 1e-20 { 0.0 } else { dc };
            let x = frame[ch] as f64;
            self.dry_buf[ch][wp] = if x.is_finite() { x } else { 0.0 };
            let dry = self.dry_buf[ch][rp];
            if ch < dry_out.len() {
                dry_out[ch] = dry as f32;
            }
            frame[ch] = (dry + (dc - dry) * mix) as f32;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FS: f64 = 48000.0;

    fn sine(freq: f64, amp: f64, secs: f64, fs: f64) -> Vec<f32> {
        (0..(secs * fs) as usize)
            .map(|i| (amp * (2.0 * std::f64::consts::PI * freq * i as f64 / fs).sin()) as f32)
            .collect()
    }

    fn run_mono(l: &mut Leveler, s: &Settings, sig: &[f32]) -> Vec<f32> {
        sig.iter()
            .map(|&x| {
                let mut f = [x];
                l.process_frame(&mut f, s);
                f[0]
            })
            .collect()
    }

    fn rms(x: &[f32]) -> f64 {
        (x.iter().map(|&v| (v as f64) * (v as f64)).sum::<f64>() / x.len() as f64).sqrt()
    }

    fn steady_gr(pr: f64, limit: f64, amp_db: f64) -> f64 {
        let mut l = Leveler::new(FS);
        let s = Settings { peak_reduction: pr, limit, ..Default::default() };
        run_mono(&mut l, &s, &sine(1000.0, db_to_lin(amp_db), 3.0, FS));
        l.gain_reduction_db()
    }

    #[test]
    fn transparent_without_peak_reduction() {
        let mut l = Leveler::new(FS);
        let s = Settings { peak_reduction: 0.0, ..Default::default() };
        let x = sine(1000.0, 0.1, 0.5, FS);
        let y = run_mono(&mut l, &s, &x);
        let (a, b) = (rms(&x[4800..]), rms(&y[4800..]));
        assert!((lin_to_db(b / a)).abs() < 0.05, "Pegel geändert: {}", lin_to_db(b / a));
        assert!(l.gain_reduction_db() < 0.001);
    }

    #[test]
    fn more_peak_reduction_more_gr() {
        let a = steady_gr(30.0, 0.0, -10.0);
        let b = steady_gr(50.0, 0.0, -10.0);
        let c = steady_gr(80.0, 0.0, -10.0);
        println!("GR @PR30/50/80, ‑10 dBFS: {a:.2} {b:.2} {c:.2}");
        assert!(a < b && b < c);
        assert!(b > 3.0 && b < 15.0, "PR50 sollte moderat regeln, ist {b:.2} dB");
    }

    #[test]
    fn ratio_compress_vs_limit() {
        // statische Steigung oberhalb des Einsatzpunkts
        let ratio = |limit: f64| {
            let g1 = steady_gr(70.0, limit, -12.0);
            let g2 = steady_gr(70.0, limit, -2.0);
            let out_change = 10.0 - (g2 - g1);
            10.0 / out_change
        };
        let rc = ratio(0.0);
        let rl = ratio(1.0);
        println!("Ratio COMPRESS ≈ {rc:.2}:1, LIMIT ≈ {rl:.2}:1");
        assert!(rc > 2.7 && rc < 4.2, "Compress-Ratio {rc}");
        assert!(rl > 10.0, "Limit-Ratio {rl}");
    }

    #[test]
    fn attack_around_ten_ms() {
        let mut l = Leveler::new(FS);
        let s = Settings { peak_reduction: 70.0, ..Default::default() };
        run_mono(&mut l, &s, &vec![0.0; 4800]);
        let burst = sine(1000.0, 0.5, 1.0, FS);
        let mut t63 = None;
        let mut grs = vec![];
        for (i, &x) in burst.iter().enumerate() {
            let mut f = [x];
            l.process_frame(&mut f, &s);
            grs.push(l.gain_reduction_db());
            let _ = i;
        }
        let final_gr = *grs.last().unwrap();
        for (i, g) in grs.iter().enumerate() {
            if *g >= final_gr * 0.63 {
                t63 = Some(i as f64 / FS * 1000.0);
                break;
            }
        }
        let t = t63.unwrap();
        println!("Attack (63 % der GR {final_gr:.1} dB): {t:.2} ms");
        assert!(t > 5.0 && t < 15.0, "Attack {t} ms");
    }

    #[test]
    fn two_stage_program_dependent_release() {
        let release_after = |secs: f64| {
            let mut l = Leveler::new(FS);
            let s = Settings { peak_reduction: 75.0, ..Default::default() };
            run_mono(&mut l, &s, &sine(1000.0, 0.5, secs, FS));
            let gr0 = l.gain_reduction_db();
            let sil = vec![0.0f32; (FS * 0.1) as usize];
            run_mono(&mut l, &s, &sil);
            let gr_100ms = l.gain_reduction_db();
            run_mono(&mut l, &s, &vec![0.0f32; (FS * 0.9) as usize]);
            let gr_1s = l.gain_reduction_db();
            (gr0, gr_100ms, gr_1s)
        };
        let short = release_after(0.3);
        let long = release_after(8.0);
        println!("Release kurz: {short:.2?}  lang: {long:.2?}");
        // schnelle Stufe: nach 100 ms deutlich weniger als vorher
        assert!(short.1 < short.0 - 2.0);
        // langsame Stufe: nach 1 s noch Restregelung vorhanden
        assert!(long.2 > 0.1);
        // programmabhängig: nach langer Regelung bleibt nach 1 s mehr übrig
        assert!(long.2 > short.2);
    }

    #[test]
    fn emphasis_reacts_more_to_highs() {
        let gr = |freq: f64, emph: f64| {
            let mut l = Leveler::new(FS);
            let s = Settings { peak_reduction: 50.0, emphasis: emph, ..Default::default() };
            run_mono(&mut l, &s, &sine(freq, 0.3, 2.0, FS));
            l.gain_reduction_db()
        };
        let flat = gr(8000.0, 0.0);
        let emph = gr(8000.0, 100.0);
        let low = (gr(100.0, 0.0), gr(100.0, 100.0));
        println!("8 kHz: flach {flat:.2}  emph {emph:.2};  100 Hz: {low:.2?}");
        assert!(emph > flat + 2.0);
        assert!((low.1 - low.0).abs() < 1.0);
    }

    #[test]
    fn stereo_is_linked() {
        let mut l = Leveler::new(FS);
        let s = Settings { peak_reduction: 60.0, ..Default::default() };
        let x = sine(1000.0, 0.5, 1.0, FS);
        let mut out_r = vec![];
        for &v in &x {
            let mut f = [v, v * 0.01];
            l.process_frame(&mut f, &s);
            out_r.push(f[1]);
        }
        // rechter Kanal (leise) wird trotzdem mitgeregelt
        let r_gain = rms(&out_r[24000..]) / (rms(&x[24000..]) * 0.01);
        assert!(lin_to_db(r_gain) < -3.0);
    }

    #[test]
    fn makeup_gain_and_mix() {
        let mut l = Leveler::new(FS);
        let s = Settings { peak_reduction: 0.0, gain_db: 6.0, ..Default::default() };
        let x = sine(1000.0, 0.05, 0.5, FS);
        let y = run_mono(&mut l, &s, &x);
        let d = lin_to_db(rms(&y[4800..]) / rms(&x[4800..]));
        assert!((d - 6.0).abs() < 0.1, "Make-up {d}");

        let mut l = Leveler::new(FS);
        let s = Settings { peak_reduction: 100.0, gain_db: 12.0, mix: 0.0, ..Default::default() };
        let y = run_mono(&mut l, &s, &x);
        assert_eq!(x, y, "Mix 0 muss das Eingangssignal liefern");
    }

    fn thd_at(amp: f64) -> f64 {
        let mut l = Leveler::new(FS);
        let s = Settings { peak_reduction: 0.0, gain_db: 0.0, ..Default::default() };
        let x = sine(1000.0, amp, 0.5, FS);
        let y = run_mono(&mut l, &s, &x);
        // THD: Grundwelle (Sinus + Kosinus, Phase frei) per Projektion abziehen
        let ys = &y[4800..];
        let (mut ps, mut pc) = (0.0, 0.0);
        let w = 2.0 * std::f64::consts::PI * 1000.0 / FS;
        for (i, &v) in ys.iter().enumerate() {
            let t = (i + 4800) as f64 * w;
            ps += v as f64 * t.sin();
            pc += v as f64 * t.cos();
        }
        let k = 2.0 / ys.len() as f64;
        let (ps, pc) = (ps * k, pc * k);
        let err: f64 = ys
            .iter()
            .enumerate()
            .map(|(i, &v)| {
                let t = (i + 4800) as f64 * w;
                let r = v as f64 - ps * t.sin() - pc * t.cos();
                r * r
            })
            .sum::<f64>()
            / ys.len() as f64;
        let thd = err.sqrt() / ((ps * ps + pc * pc) / 2.0).sqrt();
        thd
    }

    #[test]
    fn tube_is_gentle_and_bounded() {
        // Kalibrierung 0 VU = −18 dBFS: +10 dBm ≈ −12 dBFS, +16 dBm ≈ −6 dBFS (Sinus-RMS)
        let pk = |dbfs_rms: f64| db_to_lin(dbfs_rms) * std::f64::consts::SQRT_2;
        let t10 = thd_at(pk(-12.0));
        let t16 = thd_at(pk(-6.0));
        let t0 = thd_at(0.99);
        println!("Klirr: +10 dBm {:.2} %, +16 dBm {:.2} %, 0 dBFS {:.2} %", t10 * 100.0, t16 * 100.0, t0 * 100.0);
        assert!(t10 < 0.0035, "Original: < 0,35 % bei +10 dBm");
        assert!(t16 < 0.0075, "Original: < 0,75 % bei +16 dBm");
        assert!(t0 > t16 && t0 < 0.03);
    }

    #[test]
    fn stable_with_extreme_input() {
        let mut l = Leveler::new(44100.0);
        let s = Settings { peak_reduction: 100.0, limit: 1.0, emphasis: 100.0, gain_db: 30.0, mix: 1.0, auto_gain: 1.0 };
        let mut lcg = 1u32;
        for _ in 0..200_000 {
            lcg = lcg.wrapping_mul(1664525).wrapping_add(1013904223);
            let v = ((lcg >> 8) as f32 / (1u32 << 24) as f32 - 0.5) * 20.0;
            let mut f = [v, -v];
            l.process_frame(&mut f, &s);
            assert!(f[0].is_finite() && f[1].is_finite());
        }
        // Stille danach: gibt wieder frei, keine Denormal-/NaN-Reste
        for _ in 0..(44100 * 20) {
            let mut f = [0.0f32, 0.0];
            l.process_frame(&mut f, &s);
            assert!(f[0].is_finite());
        }
        assert!(l.gain_reduction_db() < 1.0, "Rest-GR {}", l.gain_reduction_db());
    }

    #[test]
    fn sample_rate_independent() {
        let gr = |fs: f64| {
            let mut l = Leveler::new(fs);
            let s = Settings { peak_reduction: 60.0, ..Default::default() };
            run_mono(&mut l, &s, &sine(1000.0, 0.3, 2.0, fs));
            l.gain_reduction_db()
        };
        let (a, b) = (gr(44100.0), gr(192000.0));
        println!("GR 44,1 k: {a:.2}  192 k: {b:.2}");
        assert!((a - b).abs() < 0.5);
    }
}

#[cfg(test)]
mod la2a_traits {
    use super::*;
    const FS: f64 = 48000.0;

    fn tone(l: &mut Leveler, s: &Settings, amp: f64, freq: f64, secs: f64) {
        for i in 0..(secs * FS) as usize {
            let mut f = [(amp * (2.0 * std::f64::consts::PI * freq * i as f64 / FS).sin()) as f32];
            l.process_frame(&mut f, s);
        }
    }

    fn silence_until_released(l: &mut Leveler, s: &Settings, below_db: f64) -> f64 {
        let mut n = 0usize;
        while l.gain_reduction_db() > below_db && n < (FS * 60.0) as usize {
            let mut f = [0.0f32];
            l.process_frame(&mut f, s);
            n += 1;
        }
        n as f64 / FS
    }

    #[test]
    fn gain_does_not_change_compression() {
        let gr = |gain_db: f64| {
            let mut l = Leveler::new(FS);
            let s = Settings { peak_reduction: 60.0, gain_db, ..Default::default() };
            tone(&mut l, &s, 0.3, 1000.0, 2.0);
            l.gain_reduction_db()
        };
        assert!((gr(-10.0) - gr(30.0)).abs() < 1e-9);
    }

    #[test]
    fn full_release_one_to_fifteen_seconds() {
        let s = Settings { peak_reduction: 70.0, ..Default::default() };
        let mut a = Leveler::new(FS);
        tone(&mut a, &s, 0.2, 1000.0, 0.3);
        let short = silence_until_released(&mut a, &s, 0.1);
        let mut b = Leveler::new(FS);
        tone(&mut b, &s, 0.7, 1000.0, 20.0);
        let long = silence_until_released(&mut b, &s, 0.1);
        println!("volle Release: kurz/leicht {short:.2} s, lang/stark {long:.2} s");
        assert!(short >= 0.5 && short < 6.0);
        assert!(long > short * 1.8 && long < 20.0);
    }

    #[test]
    fn max_gain_reduction_about_40_db() {
        let mut l = Leveler::new(FS);
        let s = Settings { peak_reduction: 100.0, limit: 1.0, ..Default::default() };
        tone(&mut l, &s, 10.0, 1000.0, 2.0);
        let gr = l.gain_reduction_db();
        println!("max. GR {gr:.1} dB");
        assert!(gr <= 40.5 && gr > 20.0);
    }

    #[test]
    fn sub_bass_triggers_less() {
        let gr = |freq: f64| {
            let mut l = Leveler::new(FS);
            let s = Settings { peak_reduction: 60.0, ..Default::default() };
            tone(&mut l, &s, 0.3, freq, 3.0);
            l.gain_reduction_db()
        };
        let (sub, mid) = (gr(25.0), gr(1000.0));
        println!("GR 25 Hz {sub:.2} dB, 1 kHz {mid:.2} dB");
        assert!(sub < mid - 1.0);
    }
}

#[cfg(test)]
mod review_fixes {
    use super::*;
    const FS: f64 = 48000.0;

    fn sine_gain_db(freq: f64, fs: f64, mix: f64) -> f64 {
        let mut l = Leveler::new(fs);
        let s = Settings { peak_reduction: 0.0, mix, ..Default::default() };
        let n = (fs * 0.5) as usize;
        let (mut ei, mut eo) = (0.0, 0.0);
        for i in 0..n {
            let x = 0.05 * (2.0 * std::f64::consts::PI * freq * i as f64 / fs).sin();
            let mut f = [x as f32];
            l.process_frame(&mut f, &s);
            if i > n / 4 {
                ei += x * x;
                eo += (f[0] as f64).powi(2);
            }
        }
        10.0 * (eo / ei).log10()
    }

    #[test]
    fn flat_frequency_response() {
        for fs in [44100.0, 48000.0, 96000.0] {
            for f in [20.0, 1000.0, 10000.0, 20000.0] {
                if f < fs / 2.0 {
                    let d = sine_gain_db(f, fs, 1.0);
                    let dm = sine_gain_db(f, fs, 0.5);
                    println!("fs {fs} f {f}: {d:.3} dB (mix 50 %: {dm:.3} dB)");
                    assert!(d.abs() < 0.5 && dm.abs() < 0.5, "fs {fs} f {f}: {d} / {dm}");
                }
            }
        }
    }

    #[test]
    fn survives_nan_input() {
        let mut l = Leveler::new(FS);
        let s = Settings { peak_reduction: 60.0, ..Default::default() };
        let mut f = [f32::NAN, f32::INFINITY];
        l.process_frame(&mut f, &s);
        for i in 0..48000 {
            let x = 0.5 * (i as f32 * 0.13).sin();
            let mut f = [x, x];
            l.process_frame(&mut f, &s);
            assert!(f[0].is_finite() && f[1].is_finite());
        }
        assert!(l.gain_reduction_db() > 3.0, "Regelung muss weiterlaufen");
    }

    #[test]
    fn half_release_in_about_60_ms() {
        for (amp, secs) in [(0.25, 0.5), (0.5, 1.0)] {
            let mut l = Leveler::new(FS);
            let s = Settings { peak_reduction: 70.0, ..Default::default() };
            for i in 0..(FS * secs) as usize {
                let mut f = [(amp * (2.0 * std::f64::consts::PI * 1000.0 * i as f64 / FS).sin()) as f32];
                l.process_frame(&mut f, &s);
            }
            let gr0 = l.gain_reduction_db();
            let mut n = 0;
            while l.gain_reduction_db() > gr0 * 0.5 {
                let mut f = [0.0f32];
                l.process_frame(&mut f, &s);
                n += 1;
            }
            let ms = n as f64 / FS * 1000.0;
            println!("GR {gr0:.1} dB → 50 % nach {ms:.0} ms");
            assert!(ms > 25.0 && ms < 150.0);
        }
    }

    #[test]
    fn long_heavy_compression_releases_slowly() {
        let mut l = Leveler::new(FS);
        let s = Settings { peak_reduction: 80.0, ..Default::default() };
        for i in 0..(FS * 30.0) as usize {
            let mut f = [(0.7 * (2.0 * std::f64::consts::PI * 1000.0 * i as f64 / FS).sin()) as f32];
            l.process_frame(&mut f, &s);
        }
        let m = l.memory();
        let mut n = 0;
        while l.gain_reduction_db() > 0.1 && n < (FS * 60.0) as usize {
            let mut f = [0.0f32];
            l.process_frame(&mut f, &s);
            n += 1;
        }
        let t = n as f64 / FS;
        println!("nach 30 s starker Regelung: memory {m:.2}, volle Release {t:.1} s");
        assert!(m > 0.8);
        assert!(t > 8.0 && t < 18.0);
    }
}

#[cfg(test)]
mod auto_gain_tests {
    use super::*;
    const FS: f64 = 48000.0;

    fn out_level_db(auto: f64) -> (f64, f64) {
        let mut l = Leveler::new(FS);
        let s = Settings { peak_reduction: 70.0, auto_gain: auto, ..Default::default() };
        let n = (FS * 8.0) as usize;
        let (mut ei, mut eo) = (0.0, 0.0);
        for i in 0..n {
            let x = 0.2 * (2.0 * std::f64::consts::PI * 1000.0 * i as f64 / FS).sin();
            let mut f = [x as f32];
            l.process_frame(&mut f, &s);
            if i > n * 3 / 4 {
                ei += x * x;
                eo += (f[0] as f64).powi(2);
            }
        }
        (10.0 * (eo / ei).log10(), l.auto_gain_db())
    }

    #[test]
    fn auto_gain_restores_level() {
        let (off, _) = out_level_db(0.0);
        let (on, a) = out_level_db(1.0);
        println!("Ausgang ggü. Eingang: AUTO aus {off:.2} dB, an {on:.2} dB (Anhebung {a:.2} dB)");
        assert!(off < -6.0);
        assert!(on.abs() < 1.0);
    }
}

#[cfg(test)]
mod oversampling_tests {
    use super::*;

    fn gain_db(fs: f64, factor: usize, freq: f64, mix: f64) -> f64 {
        let mut l = Leveler::new(fs);
        l.set_oversampling(factor);
        let s = Settings { peak_reduction: 0.0, mix, ..Default::default() };
        let n = (fs * 0.4) as usize;
        let (mut ei, mut eo) = (0.0, 0.0);
        for i in 0..n {
            let x = 0.05 * (2.0 * std::f64::consts::PI * freq * i as f64 / fs).sin();
            let mut f = [x as f32];
            l.process_frame(&mut f, &s);
            if i > n / 4 {
                ei += x * x;
                eo += (f[0] as f64).powi(2);
            }
        }
        10.0 * (eo / ei).log10()
    }

    #[test]
    fn oversampled_response_flat_and_mix_aligned() {
        for factor in [2, 4] {
            for (fs, fmax) in [(44100.0, 19000.0), (48000.0, 20000.0)] {
                for f in [50.0, 1000.0, 10000.0, fmax] {
                    let d = gain_db(fs, factor, f, 1.0);
                    let m = gain_db(fs, factor, f, 0.5);
                    assert!(d.abs() < 0.3 && m.abs() < 0.3, "{factor}× fs {fs} f {f}: {d:.3} / mix {m:.3}");
                }
            }
        }
    }

    /// Aliasing: 9 kHz bei 44,1 kHz, heiß angefahren → Spiegelprodukte unterhalb der Grundwelle
    fn alias_db(factor: usize) -> f64 {
        let fs = 44100.0;
        let mut l = Leveler::new(fs);
        l.set_oversampling(factor);
        let s = Settings { peak_reduction: 0.0, gain_db: 20.0, ..Default::default() };
        let n = 1 << 15;
        let f0 = 9000.0;
        let mut y = Vec::with_capacity(n);
        for i in 0..(n + 4096) {
            let x = 0.9 * (2.0 * std::f64::consts::PI * f0 * i as f64 / fs).sin();
            let mut f = [x as f32];
            l.process_frame(&mut f, &s);
            if i >= 4096 {
                y.push(f[0] as f64);
            }
        }
        // 3. Harmonische 27 kHz spiegelt auf 17,1 kHz – Pegel per Goertzel relativ zur Grundwelle
        let goertzel = |freq: f64| {
            let w = 2.0 * std::f64::consts::PI * freq / fs;
            let (mut s1, mut s2) = (0.0, 0.0);
            for (i, &v) in y.iter().enumerate() {
                let win = 0.5 - 0.5 * (2.0 * std::f64::consts::PI * i as f64 / n as f64).cos();
                let s0 = v * win + 2.0 * w.cos() * s1 - s2;
                s2 = s1;
                s1 = s0;
            }
            (s1 * s1 + s2 * s2 - 2.0 * w.cos() * s1 * s2).sqrt()
        };
        20.0 * (goertzel(fs - 3.0 * f0) / goertzel(f0)).log10()
    }

    #[test]
    fn oversampling_reduces_aliasing() {
        let a1 = alias_db(1);
        let a2 = alias_db(2);
        let a4 = alias_db(4);
        println!("Aliasing (27 kHz → 17,1 kHz) bei +20 dB Gain: 1× {a1:.1} dBc, 2× {a2:.1} dBc, 4× {a4:.1} dBc");
        assert!(a2 < a1 - 15.0);
        assert!(a4 < a1 - 15.0);
    }

    #[test]
    fn latency_reported() {
        let mut l = Leveler::new(48000.0);
        for (f, lat) in [(1, 0), (2, 47), (4, 52)] {
            l.set_oversampling(f);
            assert_eq!(l.latency(), lat);
        }
    }
}
