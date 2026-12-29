use crate::local_import::import_file;
use crate::media_io::{
    MediaErr, check_space, check_storage, ensure_dir_700, report_stage, storage_io_err,
};
use std::f64::consts::PI;
use std::fs::{self, File};
use std::io::{BufWriter, Write};
use std::path::Path;
use tempfile::Builder;

pub const TRACK_ID: &str = "EchoTrial01";
const ARTIST: &str = "Echo KTV";
const TITLE: &str = "灯火亮起来";
const RATE: usize = 24_000;

const PHRASES: [(&str, [i32; 8]); 8] = [
    ("窗外的灯火亮起来", [66, 66, 69, 71, 69, 66, 64, 62]),
    ("跟着晚风轻轻摇摆", [64, 66, 69, 66, 64, 62, 61, 64]),
    ("等你开口唱第一拍", [66, 66, 69, 71, 73, 71, 69, 66]),
    ("让整个房间醒过来", [64, 62, 64, 66, 69, 66, 64, 62]),
    (
        "Meet me in the city lights",
        [69, 71, 73, 74, 73, 71, 69, 0],
    ),
    (
        "Keep the beat and hold it tight",
        [66, 69, 71, 69, 66, 64, 64, 0],
    ),
    (
        "All our voices fill the sky",
        [62, 66, 69, 71, 73, 71, 69, 0],
    ),
    (
        "Sing beneath the city lights",
        [66, 64, 62, 64, 66, 64, 62, 0],
    ),
];

const CHORDS: [[i32; 5]; 8] = [
    [43, 54, 59, 62, 69],
    [45, 52, 57, 61, 66],
    [42, 54, 57, 61, 64],
    [47, 54, 57, 62, 66],
    [43, 54, 59, 62, 69],
    [45, 52, 57, 62, 64],
    [38, 54, 57, 62, 64],
    [38, 52, 57, 62, 66],
];

// Match the public synthesizer's deterministic hi-hat and snare samples.
// These two stream parameters come from numpy.random.default_rng(47).bit_generator.state.
fn percussion_noise() -> impl Iterator<Item = f64> {
    let mut state: u128 = 0x66c33aeb73a67d71c14b0875183070aa;
    let increment: u128 = 0xfc1f11abd09f02670d464396b8c2a7f9;
    std::iter::from_fn(move || {
        // PCG64 (XSL RR 128/64), then the high 53 bits scaled to [-1, 1).
        state = state
            .wrapping_mul(0x2360ed051fc65da44385df649fccf645)
            .wrapping_add(increment);
        let bits = ((state ^ (state >> 64)) as u64).rotate_right((state >> 122) as u32);
        Some((bits >> 11) as f64 * (2.0 / ((1u64 << 53) as f64)) - 1.0)
    })
}

fn add_note(
    mix: &mut [[f64; 2]],
    beat: f64,
    pitch: i32,
    length: f64,
    gain: f64,
    pan: f64,
    decay: f64,
) {
    let rate_f = RATE as f64;
    let start = (beat * rate_f / 2.0).round() as usize;
    if start >= mix.len() {
        return;
    }
    let size = ((length * rate_f / 2.0).round() as usize).min(mix.len() - start);
    let freq = 440.0 * 2.0f64.powf((pitch - 69) as f64 / 12.0);
    let dur = size as f64 / rate_f;
    for k in 0..size {
        let t = k as f64 / rate_f;
        let phase = 2.0 * PI * freq * t;
        let tone = phase.sin() + 0.16 * (2.005 * phase).sin() + 0.06 * (3.0 * phase).sin();
        let env = (150.0 * t).min(1.0) * (-decay * t).exp() * ((dur - t) * 19.0).min(1.0);
        let s = gain * tone * env;
        mix[start + k][0] += s * (1.0 - pan);
        mix[start + k][1] += s * (1.0 + pan);
    }
}

fn compose_wav(path: &Path) -> Result<(), MediaErr> {
    let rate_f = RATE as f64;
    let total_frames = RATE * 36;
    let mut mix = vec![[0.0f64; 2]; total_frames];
    let drum_len = RATE / 4;
    let noise: Vec<f64> = percussion_noise().take(drum_len).collect();
    let kick: Vec<f64> = (0..drum_len)
        .map(|k| {
            let t = k as f64 / rate_f;
            (2.0 * PI * (54.0 * t + 1.8 * (1.0 - (-31.0 * t).exp()))).sin() * (-21.0 * t).exp()
        })
        .collect();

    for bar in 0..18usize {
        let beat = (bar * 4) as f64;
        let chord = CHORDS[(bar as isize - 2).rem_euclid(CHORDS.len() as isize) as usize];
        for (i, &key) in chord[1..].iter().enumerate() {
            add_note(
                &mut mix,
                beat + i as f64 * 0.025,
                key,
                3.85,
                0.09,
                (i as f64 - 1.5) * 0.25,
                1.4,
            );
            add_note(
                &mut mix,
                beat + 1.5 + i as f64 * 0.5,
                key + 12,
                0.8,
                0.05,
                (0.5 - i as f64) * 0.18,
                5.0,
            );
        }
        for delay in [0.0, 2.5] {
            add_note(&mut mix, beat + delay, chord[0] - 12, 2.0, 0.21, 0.0, 1.8);
        }
        for step in 0..8usize {
            let start = (bar * 8 + step) * drum_len;
            let hat_gain = if step % 2 == 1 { 0.026 } else { 0.011 };
            for k in 0..drum_len {
                let t = k as f64 / rate_f;
                let prev = if k == 0 { 0.0 } else { noise[k - 1] };
                let mut d = (noise[k] - prev) * (-80.0 * t).exp() * hat_gain;
                if step == 0 || step == 5 {
                    d += 0.23 * kick[k];
                }
                if step == 2 || step == 6 {
                    d += 0.063 * noise[k] * (-27.0 * t).exp();
                }
                mix[start + k][0] += d;
                mix[start + k][1] += d;
            }
        }
    }

    for (n, (_, melody)) in PHRASES.iter().enumerate() {
        for (step, &key) in melody.iter().enumerate() {
            if key > 0 {
                add_note(
                    &mut mix,
                    (8 + n * 8 + step) as f64,
                    key,
                    if step >= 6 { 1.7 } else { 0.94 },
                    0.15,
                    0.0,
                    2.4,
                );
            }
        }
    }

    let fade_start = total_frames - RATE;
    for k in 0..RATE {
        let g = 1.0 - (k as f64 / (RATE - 1) as f64);
        mix[fade_start + k][0] *= g;
        mix[fade_start + k][1] *= g;
    }

    let mut w = BufWriter::new(File::create(path).map_err(storage_io_err)?);
    let data_bytes = (total_frames * 4) as u32;
    let sr = RATE as u32;
    let header: [&[u8]; 12] = [
        b"RIFF",
        &(36 + data_bytes).to_le_bytes(),
        b"WAVE",
        b"fmt ",
        &16u32.to_le_bytes(),
        &1u16.to_le_bytes(),
        &2u16.to_le_bytes(),
        &sr.to_le_bytes(),
        &(sr * 4).to_le_bytes(),
        &4u16.to_le_bytes(),
        &16u16.to_le_bytes(),
        b"data",
    ];
    for part in header {
        w.write_all(part).map_err(storage_io_err)?;
    }
    w.write_all(&data_bytes.to_le_bytes())
        .map_err(storage_io_err)?;
    for [l, r] in &mix {
        w.write_all(&((l.tanh() * 29_000.0) as i16).to_le_bytes())
            .map_err(storage_io_err)?;
        w.write_all(&((r.tanh() * 29_000.0) as i16).to_le_bytes())
            .map_err(storage_io_err)?;
    }
    w.flush().map_err(storage_io_err)
}

pub fn install(
    root: &Path,
    stage: &dyn Fn(&str),
    storage_ok: &dyn Fn() -> bool,
) -> Result<String, MediaErr> {
    check_storage(root, storage_ok)?;
    ensure_dir_700(root)?;
    check_space(root)?;
    let tmp = Builder::new()
        .prefix(".practice-")
        .tempdir_in(root)
        .map_err(storage_io_err)?;
    let song = tmp.path().join(format!("{ARTIST} - {TITLE} [伴奏].wav"));
    report_stage(root, "正在准备试唱伴奏", stage, storage_ok)?;
    compose_wav(&song)?;
    let lrc: String = PHRASES
        .iter()
        .enumerate()
        .map(|(i, (text, _))| format!("[00:{:02}.00]{text}\n", 4 + i * 4))
        .collect();
    fs::write(song.with_extension("lrc"), lrc.as_bytes()).map_err(storage_io_err)?;
    import_file(&song, root, true, storage_ok)
}

#[cfg(test)]
mod tests {
    // Fault: changing the percussion sequence changes the recording.
    // Stereo reference frames from the pinned public practice.compose(). Allow one PCM step for libm.
    #[test]
    fn reference_arrangement_matches_intro_melody_and_fade() {
        let dir = tempfile::tempdir().unwrap();
        let wav = dir.path().join("city.wav");
        super::compose_wav(&wav).unwrap();
        let data = std::fs::read(&wav).unwrap();
        for (frame, expected) in [
            (0, [154, 154]),
            (1, [201, 200]),
            (22, [4844, 4580]),
            (6010, [9967, 9962]),
            (12365, [-1975, -2714]),
            (36900, [-2652, -1354]),
            (96112, [-2103, -816]),
            (347111, [3099, 2891]),
            (682129, [-1079, -894]),
            (814305, [-1257, -1281]),
            (863999, [0, 0]),
        ] {
            for (channel, sample) in expected.into_iter().enumerate() {
                let i = 44 + 4 * frame + 2 * channel;
                let value = i16::from_le_bytes([data[i], data[i + 1]]);
                assert!(
                    value.abs_diff(sample) <= 1,
                    "frame {frame} channel {channel} expected {sample}, got {value}"
                );
            }
        }
    }
}
