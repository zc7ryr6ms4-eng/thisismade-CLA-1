//! Linearphasiges Oversampling (1×, 2×, 4×) mit FIR-Halbbandfiltern.
//!
//! * Stufe 1 (Basis ↔ 2×): 95 Taps, Kaiser β = 9 → Durchlass bis ~0,45·fs, Sperrdämpfung > 85 dB
//! * Stufe 2 (2× ↔ 4×): 19 Taps (Übergangsband ist hier sehr breit)
//! * Alle Puffer werden beim Erzeugen angelegt – `process` alloziert nicht.
//! * Latenz in Basis-Abtastwerten ist ganzzahlig (eine kleine Zusatzverzögerung im 4×-Takt
//!   rundet auf), damit Dry-Pfad und Host-Latenz exakt passen.

const TAPS_1: usize = 95; // 4k+3 → echter Halbbandfilter
const TAPS_2: usize = 19;
/// Zusatzverzögerung im 4×-Takt, damit (TAPS_2 − 1 + PAD_4X) durch 4 teilbar ist
const PAD_4X: usize = (4 - (TAPS_2 - 1) % 4) % 4;

/// Modifizierte Besselfunktion 0. Ordnung (für das Kaiser-Fenster).
fn bessel_i0(x: f64) -> f64 {
    let mut sum = 1.0;
    let mut term = 1.0;
    let q = x * x / 4.0;
    for k in 1..60 {
        term *= q / (k as f64 * k as f64);
        sum += term;
        if term < 1e-17 * sum {
            break;
        }
    }
    sum
}

/// Halbband-Tiefpass (Grenze bei ¼ der hohen Abtastrate), Kaiser-gefenstert, DC-Verstärkung 1.
fn halfband(n: usize, beta: f64) -> Vec<f64> {
    let m = (n - 1) as f64 / 2.0;
    let mut h: Vec<f64> = (0..n)
        .map(|i| {
            let t = i as f64 - m;
            let sinc = if t == 0.0 { 0.5 } else { (std::f64::consts::PI * 0.5 * t).sin() / (std::f64::consts::PI * t) };
            let r = t / m;
            let w = bessel_i0(beta * (1.0 - r * r).max(0.0).sqrt()) / bessel_i0(beta);
            sinc * w
        })
        .collect();
    let s: f64 = h.iter().sum();
    for v in &mut h {
        *v /= s;
    }
    h
}

#[derive(Clone, Debug)]
struct Fir {
    h: Vec<f64>,
    buf: Vec<f64>, // doppelt lang → zusammenhängende Faltung ohne Modulo
    pos: usize,
}

impl Fir {
    fn new(h: Vec<f64>) -> Self {
        let n = h.len();
        Self { h, buf: vec![0.0; 2 * n], pos: 0 }
    }
    #[inline]
    fn push(&mut self, x: f64) {
        let n = self.h.len();
        self.pos = if self.pos == 0 { n - 1 } else { self.pos - 1 };
        self.buf[self.pos] = x;
        self.buf[self.pos + n] = x;
    }
    #[inline]
    fn out(&self) -> f64 {
        let w = &self.buf[self.pos..self.pos + self.h.len()];
        self.h.iter().zip(w).map(|(a, b)| a * b).sum()
    }
    fn clear(&mut self) {
        self.buf.iter_mut().for_each(|v| *v = 0.0);
        self.pos = 0;
    }
}

/// Ein Faktor-2-Glied: Hochtasten (Nullen einfügen + Filter) und Heruntertasten (Filter + jeden 2.).
#[derive(Clone, Debug)]
struct Stage {
    up: Fir,
    down: Fir,
}

impl Stage {
    fn new(taps: usize, beta: f64) -> Self {
        let h = halfband(taps, beta);
        Self { up: Fir::new(h.clone()), down: Fir::new(h) }
    }
    #[inline]
    fn upsample(&mut self, x: f64) -> [f64; 2] {
        self.up.push(2.0 * x);
        let a = self.up.out();
        self.up.push(0.0);
        let b = self.up.out();
        [a, b]
    }
    #[inline]
    fn downsample(&mut self, a: f64, b: f64) -> f64 {
        // gerade Phase abgreifen: passt zur Lage der Eingangswerte beim Hochtasten
        self.down.push(a);
        let o = self.down.out();
        self.down.push(b);
        o
    }
    fn clear(&mut self) {
        self.up.clear();
        self.down.clear();
    }
}

/// Oversampler für einen Kanal.
#[derive(Clone, Debug)]
pub struct Oversampler {
    factor: usize,
    s1: Stage,
    s2: Stage,
    pad: [f64; 4],
    pad_pos: usize,
}

impl Default for Oversampler {
    fn default() -> Self {
        Self::new()
    }
}

impl Oversampler {
    pub fn new() -> Self {
        Self { factor: 1, s1: Stage::new(TAPS_1, 9.0), s2: Stage::new(TAPS_2, 7.0), pad: [0.0; 4], pad_pos: 0 }
    }

    /// Faktor 1, 2 oder 4 (andere Werte werden auf den nächsten gültigen gesetzt). Leert die Puffer.
    pub fn set_factor(&mut self, factor: usize) {
        self.factor = match factor {
            0 | 1 => 1,
            2 | 3 => 2,
            _ => 4,
        };
        self.clear();
    }

    pub fn factor(&self) -> usize {
        self.factor
    }

    pub fn clear(&mut self) {
        self.s1.clear();
        self.s2.clear();
        self.pad = [0.0; 4];
        self.pad_pos = 0;
    }

    /// Latenz in Basis-Abtastwerten für einen Faktor.
    pub fn latency_for(factor: usize) -> usize {
        let l1 = TAPS_1 - 1; // Hoch + Runter: je (N−1)/2 im 2×-Takt → (N−1)/2 Basis-Samples
        match factor {
            0 | 1 => 0,
            2 | 3 => l1 / 2,
            _ => l1 / 2 + (TAPS_2 - 1 + PAD_4X) / 4,
        }
    }

    pub fn latency(&self) -> usize {
        Self::latency_for(self.factor)
    }

    #[inline]
    fn pad(&mut self, x: f64) -> f64 {
        if PAD_4X == 0 {
            return x;
        }
        let out = self.pad[self.pad_pos];
        self.pad[self.pad_pos] = x;
        self.pad_pos = (self.pad_pos + 1) % PAD_4X;
        out
    }

    /// Verarbeitet einen Basis-Abtastwert: hochtasten, `f` im hohen Takt anwenden, heruntertasten.
    #[inline]
    pub fn process(&mut self, x: f64, f: &mut impl FnMut(f64) -> f64) -> f64 {
        match self.factor {
            1 => f(x),
            2 => {
                let [a, b] = self.s1.upsample(x);
                let (ya, yb) = (f(a), f(b));
                self.s1.downsample(ya, yb)
            }
            _ => {
                let [a, b] = self.s1.upsample(x);
                let mut half = [0.0; 2];
                for (k, v) in [a, b].into_iter().enumerate() {
                    let [c, d] = self.s2.upsample(v);
                    let yc = f(c);
                    let yc = self.pad(yc);
                    let yd = f(d);
                    let yd = self.pad(yd);
                    half[k] = self.s2.downsample(yc, yd);
                }
                self.s1.downsample(half[0], half[1])
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(factor: usize, sig: &[f64]) -> Vec<f64> {
        let mut os = Oversampler::new();
        os.set_factor(factor);
        sig.iter().map(|&x| os.process(x, &mut |v| v)).collect()
    }

    #[test]
    fn latency_is_exact() {
        for f in [1, 2, 4] {
            let mut imp = vec![0.0; 400];
            imp[10] = 1.0;
            let y = run(f, &imp);
            let peak = y.iter().enumerate().max_by(|a, b| a.1.abs().partial_cmp(&b.1.abs()).unwrap()).unwrap().0;
            println!("{f}×: Latenz {} (erwartet {}), Spitze {:.4}", peak - 10, Oversampler::latency_for(f), y[peak]);
            assert_eq!(peak - 10, Oversampler::latency_for(f));
            let s: f64 = y.iter().sum();
            assert!((s - 1.0).abs() < 1e-3, "DC-Verstärkung {s}");
        }
    }

    #[test]
    fn flat_passband() {
        for (fs, fmax) in [(44100.0, 19000.0), (48000.0, 20000.0), (96000.0, 20000.0)] {
            for f in [2, 4] {
                for freq in [100.0, 1000.0, 10000.0, fmax] {
                    let n = 20000;
                    let x: Vec<f64> = (0..n).map(|i| (2.0 * std::f64::consts::PI * freq * i as f64 / fs).sin()).collect();
                    let y = run(f, &x);
                    let e = |v: &[f64]| v[5000..].iter().map(|a| a * a).sum::<f64>();
                    let d = 10.0 * (e(&y) / e(&x)).log10();
                    assert!(d.abs() < 0.2, "{f}× fs {fs} f {freq}: {d:.3} dB");
                }
            }
        }
    }
}
