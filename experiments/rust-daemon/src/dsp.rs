//! PCM DSP helpers mirroring `internal/audio/dsp.go` and `tone.go`.

pub fn apply_gain(pcm: &mut [u8], gain: f64) {
    if gain == 1.0 || gain <= 0.0 || pcm.len() < 2 {
        return;
    }
    let mut i = 0;
    while i + 1 < pcm.len() {
        let s = i16::from_le_bytes([pcm[i], pcm[i + 1]]) as i32;
        let mut v = (s as f64 * gain).round() as i32;
        if v > i16::MAX as i32 {
            v = i16::MAX as i32;
        } else if v < i16::MIN as i32 {
            v = i16::MIN as i32;
        }
        let bytes = (v as i16).to_le_bytes();
        pcm[i] = bytes[0];
        pcm[i + 1] = bytes[1];
        i += 2;
    }
}

/// Root mean square level of 16-bit PCM, normalized to 0..1.
pub fn rms(pcm: &[u8]) -> f64 {
    let n = pcm.len() / 2;
    if n == 0 {
        return 0.0;
    }
    let mut sum = 0.0f64;
    let mut i = 0;
    while i + 1 < pcm.len() {
        let s = i16::from_le_bytes([pcm[i], pcm[i + 1]]) as f64;
        sum += s * s;
        i += 2;
    }
    (sum / n as f64).sqrt() / 32768.0
}

pub fn silence(rate: i32, channels: i32, frame_ms: i32) -> Vec<u8> {
    let n = (rate * frame_ms / 1000 * channels * 2).max(0) as usize;
    vec![0u8; n]
}

/// Fills 16-bit little-endian PCM with a sine wave and advances phase.
pub fn tone(pcm: &mut [u8], rate: i32, channels: i32, hz: f64, phase: &mut f64) {
    if rate <= 0 || channels <= 0 || pcm.len() < 2 {
        return;
    }
    let step = 2.0 * std::f64::consts::PI * hz / rate as f64;
    let mut i = 0;
    while i + 1 < pcm.len() {
        let s = ((*phase).sin() * 0.2 * 32767.0) as i16;
        let bytes = s.to_le_bytes();
        pcm[i] = bytes[0];
        pcm[i + 1] = bytes[1];
        *phase += step;
        if *phase > 2.0 * std::f64::consts::PI {
            *phase -= 2.0 * std::f64::consts::PI;
        }
        i += 2;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn samples(pcm: &[u8]) -> Vec<i16> {
        let mut out = Vec::with_capacity(pcm.len() / 2);
        let mut i = 0usize;
        while i + 1 < pcm.len() {
            out.push(i16::from_le_bytes([pcm[i], pcm[i + 1]]));
            i += 2;
        }
        out
    }

    #[test]
    fn apply_gain_scales_rounds_and_clips() {
        let pcm_samples: [i16; 6] = [100, -100, 1000, -1000, 32000, -32000];
        let mut pcm = Vec::new();
        for s in pcm_samples {
            pcm.extend_from_slice(&s.to_le_bytes());
        }
        apply_gain(&mut pcm, 1.5);
        assert_eq!(samples(&pcm), vec![150, -150, 1500, -1500, 32767, -32768]);
        let mut one = pcm.clone();
        apply_gain(&mut one, 1.0);
        assert_eq!(one, pcm);
        let mut zero = pcm.clone();
        apply_gain(&mut zero, 0.0);
        assert_eq!(zero, pcm);
        // Round half away from zero like Go math.Round.
        let mut half = Vec::new();
        for s in [1i16, -1, 3, -3] {
            half.extend_from_slice(&s.to_le_bytes());
        }
        apply_gain(&mut half, 0.5);
        assert_eq!(samples(&half), vec![1, -1, 2, -2]);
    }

    #[test]
    fn rms_and_silence() {
        assert_eq!(rms(&[]), 0.0);
        let max = vec![0xff, 0x7f, 0xff, 0x7f];
        assert!((rms(&max) - 0.999969).abs() < 1e-4);
        assert_eq!(rms(&[0, 0, 0, 0]), 0.0);
        let s = silence(48000, 1, 20);
        assert_eq!(s.len(), 1920);
        assert!(s.iter().all(|&b| b == 0));
    }

    #[test]
    fn tone_has_expected_shape_and_frequency() {
        let mut pcm = silence(48000, 1, 20);
        let mut phase = 0.0;
        tone(&mut pcm, 48000, 1, 440.0, &mut phase);
        let vals = samples(&pcm);
        assert_eq!(vals.len(), 960);
        let peak = vals.iter().map(|&v| v.abs()).max().unwrap();
        assert!((6000..=6600).contains(&peak), "peak {peak}");
        // 440 Hz completes 8.8 cycles in 20 ms; count positive-going zero
        // crossings between sample pairs.
        let crossings = vals.windows(2).filter(|w| w[1] >= 0 && w[0] < 0).count();
        assert!((8..=9).contains(&crossings), "crossings {crossings}");
        assert!(phase > 0.0);
    }
}
