# thisismade CLA-1

Ein **optischer Leveling-Verstärker** als VST3-Plugin (dazu CLAP), geschrieben in **Rust**,
im Design des [thisismade CDP-2](https://github.com/zc7ryr6ms4-eng/thisismade-CDP-2r).
Klanglich und technisch orientiert am klassischen Opto-Leveler aus den 1960ern (LA-2A-Prinzip):
zwei Knöpfe, eine leuchtende Zelle, und es klingt fast immer gut.

![thisismade CLA-1 – Oberfläche](data/thisismade-CLA-1.jpg)

*Die echte Oberfläche, gerendert aus dem Plugin-Code (`cargo run --release -p cla1_render -- bild.png`),
mit Beispielwerten: 7,5 dB Gain Reduction.*

## Installieren

Unter [**Releases**](../../releases/latest) liegen die fertigen Pakete:

| System | Datei | So installierst du es |
|---|---|---|
| Ubuntu / Debian | `thisismade-cla-1_*_amd64.deb` | doppelt anklicken oder `sudo apt install ./thisismade-cla-1_*_amd64.deb` → `/usr/lib/vst3` |
| Ubuntu (ohne Paket) | `thisismade-CLA-1-*-linux-x86_64-vst3.tar.gz` | nach `~/.vst3/` entpacken |
| macOS (Intel + Apple Silicon) | `thisismade-CLA-1-*-macOS.pkg` | doppelt anklicken → `/Library/Audio/Plug-Ins/VST3` |
| macOS | `thisismade-CLA-1-*-macOS.dmg` | öffnen, Installer starten oder `.vst3` auf den VST3-Ordner ziehen |

macOS: Das Plugin ist ad hoc signiert, aber nicht von Apple notarisiert. Blockiert macOS den
Installer: Systemeinstellungen → Datenschutz & Sicherheit → „Dennoch öffnen“. Nur bei
Installation per Hineinziehen zusätzlich:
`xattr -dr com.apple.quarantine "/Library/Audio/Plug-Ins/VST3/thisismade CLA-1.vst3"`.

Linux: Die Oberfläche braucht OpenGL 3.2 (übliche Grafiktreiber reichen; in VMs ohne
3D-Beschleunigung kann sich das Fenster nicht öffnen).

## Bedienung

| Element | Funktion |
|---|---|
| **01 GAIN** | Ausgangsverstärkung −10 … +30 dB (40 dB Bereich). Liegt hinter der Regelung und ändert die Kompression **nicht**. |
| **02 PEAK REDUCTION** | Pegel in die Sidechain – „wie viel“ geregelt wird (Schwelle, beeinflusst auch etwas die Ratio). |
| **03 EMPHASIS** | HF-Emphasis der Sidechain (der R37-Trimmer des Originals): flach … +12 dB Höhen → reagiert stärker auf Zischlaute und Becken. |
| **04 MIX** | Trocken/Nass für Parallelkompression (moderne Ergänzung). |
| **compress / limit** | ≈ 3:1 bzw. ≈ 20:1 („∞“), beide mit sehr weichem Knie. |
| **gr / +4 / +10** | Anzeige: Pegelreduktion oder Ausgangspegel (0 VU = +4 dBu bzw. +10 dBu, kalibriert auf −18 dBFS = +4 dBu). |
| **power** | Bypass, knackfrei überblendet. |
| Opto-Zelle (links) | leuchtet mit der Regelung; orangener Reiter = Pegelreduktion 0–20 dB; „memory“ = Gedächtnis der Zelle. |

Knöpfe: ziehen (hoch/rechts = mehr), **Shift** = fein, **Doppelklick** = Grundwert, Mausrad.

## Was das Original ausmacht – und wie es hier umgesetzt ist

| Eigenschaft des Originals | CLA-1 |
|---|---|
| T4-Zelle: Leuchtfolie + Fotowiderstand, **Attack ~10 ms** | Leuchtfolie (schnelle Hüllkurve) → Zelle, wirksamer Attack ≈ 8–10 ms, bei großen Transienten etwas schneller |
| **Zweistufige Release:** 50 % in ~60 ms, Rest in 1–15 s | schneller Teil 60 ms + langsamer Teil; volle Release je nach Vorgeschichte ≈ 1–15 s |
| **Programmabhängig:** je länger und stärker geregelt, desto langsamer die Release | „Gedächtnis“ der Zelle wächst mit Dauer *und* Tiefe der Regelung |
| **Rückgekoppelte** Regelung → sehr weiches Knie, kaum „Pumpen“ | Sidechain sieht das bereits gedämpfte Signal |
| Compress ≈ 3:1, Limit ≈ ∞:1, nichtlinear und frequenzabhängig | Leuchtfolien-Kennlinie mit Exponent → ≈ 2,5–4:1 bzw. ≈ 17–20:1 |
| max. ~40 dB Regelung, 40 dB Verstärkung | begrenzt auf 40 dB, GAIN-Bereich 40 dB |
| Sidechain-Pre-Emphasis (R37), Standard: flach | EMPHASIS-Knopf, Standard 0 = flach |
| Röhren-Ausgangsstufe (12AX7 / 12BH7 / 6AQ5), < 0,35 % Klirr bei +10 dBm | asymmetrische Röhrenkennlinie (2. + 3. Harmonische), gemessen 0,32 % @ +10 dBm, 0,64 % @ +16 dBm; ADAA gegen Aliasing |
| Ausgangsübertrager | leichte Kernsättigung im Bass |
| Gain und Peak Reduction unabhängig | GAIN wirkt erst nach der Regelung |
| VU-Meter mit GR / +4 / +10 | 7-Segment-Display + LED-Balken mit VU-Ballistik (300 ms, mittelwertbildend) |
| Stereo: zwei Geräte mit Link-Kabel | Stereo immer verlinkt (gemeinsame Sidechain) |

Warum Toningenieure das lieben: Es ist kaum möglich, damit hässlich zu komprimieren. Gesang sitzt
nach 3–6 dB Regelung ruhig im Mix, Bass wird gleichmäßig, ohne dass Attack oder Release
eingestellt werden müssen. Die langsame zweite Release-Stufe hält die Lautheit, ohne zu pumpen.

## Aus dem Quellcode

```bash
sudo apt install cargo libasound2-dev libgl-dev libjack-dev libx11-xcb-dev libxcb1-dev \
  libxcb-dri2-0-dev libxcb-icccm4-dev libxcursor-dev libxkbcommon-dev libxcb-shape0-dev libxcb-xfixes0-dev
cargo test -p cla1_dsp                        # Tests des Audio-Kerns
cargo xtask bundle thisismade_cla1 --release  # → target/bundled/thisismade CLA-1.vst3
bash packaging/build-deb.sh                   # → dist/*.deb
bash packaging/build-macos.sh                 # (auf macOS) → dist/*.pkg, dist/*.dmg
```

Jeder Push wird auf GitHub Actions gebaut und geprüft: Tests des Audio-Kerns, Steinbergs
**VST3-Validator**, **pluginval** (Strenge 8) auf Linux und macOS, Paket-Installation.
Ein Tag `v*` (oder „Run workflow“ mit Tag) veröffentlicht ein Release mit allen Paketen.

## Projektaufbau

* `dsp/` – Audio-Kern ohne Abhängigkeiten (T4-Zelle, Sidechain, Röhre, Übertrager) mit Tests
* `src/lib.rs` – Plugin (nih-plug): Parameter, Bypass, Messwerte
* `src/editor.rs` – Oberfläche im CDP-2-Design (egui)
* `standalone/` – Standalone-Fassung (nur für Tests)
* `render/` – rendert die Oberfläche ohne GPU als Bild (`data/thisismade-CLA-1.jpg`)
* `packaging/` – `.deb` (Linux), `.pkg` + `.dmg` (macOS)

## Lizenz

Quellcode: BSD 3-Clause (siehe LICENSE). Die fertigen **VST3-Binärdateien** enthalten die
VST3-Bindings `vst3-sys` und stehen deshalb unter **GPL-3.0**.

„LA-2A“ und „Teletronix“ sind Marken ihrer jeweiligen Inhaber. thisismade CLA-1 ist eine
eigenständige Entwicklung und steht in keiner Verbindung zu diesen Firmen.
