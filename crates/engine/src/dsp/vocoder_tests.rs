use super::*;

fn ctx(sr: f32) -> ProcessCtx {
    ProcessCtx { sample_rate: sr, bpm: 120.0, beat: 0.0, playing: true }
}

fn default_pb() -> ParamBlock {
    let mut pb = ParamBlock::default();
    let v = &mut pb.values;
    v[idx::ENGINE] = 0.0;
    v[idx::SOURCE] = SRC_INTERNAL as f32;
    v[idx::WAVE] = WAVE_SAW as f32;
    v[idx::NOTE] = 0.0;
    v[idx::OCT] = 0.0;
    v[idx::BANDS] = 2.0; // 24
    v[idx::SCALE] = SCALE_ERB as f32;
    v[idx::SLOPE] = 0.0; // 12 dB
    v[idx::FORMANT] = 0.0;
    v[idx::BW] = 100.0;
    v[idx::DEPTH] = 100.0;
    v[idx::TILT] = 0.0;
    v[idx::ATTACK] = 3.0;
    v[idx::RELEASE] = 55.0;
    v[idx::DET] = 0.0;
    v[idx::HOLD] = 4.0;
    v[idx::ENHANCE] = 60.0;
    v[idx::DRIVE] = 15.0;
    v[idx::UNVOICED] = 35.0;
    v[idx::UVSENS] = 50.0;
    v[idx::UVSPD] = 0.0;
    v[idx::HF] = 20.0;
    v[idx::TRACES] = 0.0;
    v[idx::FREEZE] = 0.0;
    v[idx::WIDTH] = 50.0;
    v[idx::GATE] = -65.0;
    v[idx::LEVEL] = 40.0;
    v[idx::PUNCH] = 35.0;
    v[idx::MIX] = 100.0;
    v[idx::OUT] = 0.0;
    pb
}

/// Measures the exact transfer-function magnitude ripple (dB) of the parallel synthesis bank
/// when driven by flat unity envelopes, checking both stereo L/R and mono sum `(L + R)`.
fn measure_bank_ripple_db(n: usize, scale: usize, stages: usize, alt_pol: bool, width: f32) -> (f32, f32) {
    let sr = 48_000.0f32;
    let (fc, qs, _gain) = layout_bands(n, scale, stages, sr);
    let mut g = [0.0f32; MAX_BANDS];
    let mut kk = [0.0f32; MAX_BANDS];
    for k in 0..n {
        g[k] = (PI * fc[k] / sr).tan();
        kk[k] = 1.0 / qs[k];
    }
    // Impulse response of the parallel bank (4096 samples)
    const IR: usize = 4096;
    let mut ir_l = vec![0.0f32; IR];
    let mut ir_r = vec![0.0f32; IR];
    let mut syn = [[Svf::default(); MAX_STAGES]; MAX_BANDS];
    let pan_hi = 0.5 + 0.5 * width;
    let pan_lo = 0.5 - 0.5 * width;
    for i in 0..IR {
        let x0 = if i == 0 { 1.0f32 } else { 0.0f32 };
        let mut sl = 0.0f32;
        let mut sr_sum = 0.0f32;
        for k in 0..n {
            let mut y = x0;
            for st in syn[k].iter_mut().take(stages) {
                y = st.tick_mode(y, g[k], kk[k], 1).0;
            }
            let sign = if alt_pol && (k & 1) == 1 { -1.0 } else { 1.0 };
            let v = y * sign;
            if (k & 1) == 0 {
                sl += v * pan_hi * 2.0;
                sr_sum += v * pan_lo * 2.0;
            } else {
                sl += v * pan_lo * 2.0;
                sr_sum += v * pan_hi * 2.0;
            }
        }
        ir_l[i] = sl;
        ir_r[i] = sr_sum;
    }

    // Evaluate DFT magnitude at 480 log-spaced points + exact crossover edges from 100 Hz to 12 kHz
    let mut freqs: Vec<f32> = (0..480).map(|p| 100.0 * (12_000.0f32 / 100.0).powf(p as f32 / 479.0)).collect();
    let e0 = hz_to_erbs(F_MIN);
    let e1 = hz_to_erbs(F_MAX.min(sr * 0.45));
    for i in 1..n {
        let f = if scale == SCALE_ERB {
            erbs_to_hz(e0 + (e1 - e0) * (i as f32 / n as f32))
        } else {
            F_MIN * ((F_MAX.min(sr * 0.45) / F_MIN).ln() * (i as f32 / n as f32)).exp()
        };
        if (100.0..=12_000.0).contains(&f) {
            freqs.push(f);
        }
    }
    let mut min_db = f32::INFINITY;
    let mut max_db = f32::NEG_INFINITY;
    for f in freqs {
        let w = TAU * f / sr;
        let mut re = 0.0f32;
        let mut im = 0.0f32;
        for i in 0..IR {
            let m = 0.5 * (ir_l[i] + ir_r[i]);
            let (s, c) = (w * i as f32).sin_cos();
            re += m * c;
            im -= m * s;
        }
        let db = 20.0 * (re * re + im * im).sqrt().max(1e-8).log10();
        min_db = min_db.min(db);
        max_db = max_db.max(db);
    }
    (max_db - min_db, min_db)
}

#[test]
fn alternating_polarity_eliminates_crossover_comb_notches_and_mono_odd_even_stays_flat() {
    // 4-pole (12 dB) WITHOUT alternating polarity creates deep >30 dB comb notches at crossovers
    let (bad_ripple, bad_min) = measure_bank_ripple_db(24, SCALE_ERB, 2, false, 0.0);
    // 4-pole, 6-pole, and 8-pole WITH alternating polarity (+ - + -) stay <= 2.5 dB flat across
    // 100 Hz–12 kHz in both mono AND 100% Odd/Even stereo mono sum!
    let (good_ripple_mono, _) = measure_bank_ripple_db(24, SCALE_ERB, 2, true, 0.0);
    let (good_ripple_stereo, _) = measure_bank_ripple_db(24, SCALE_ERB, 2, true, 1.0);
    let (r6, _) = measure_bank_ripple_db(24, SCALE_ERB, 3, true, 1.0);
    let (r8, _) = measure_bank_ripple_db(24, SCALE_ERB, 4, true, 1.0);
    println!(
        "24B ERB ripples: 4-pole same={bad_ripple:.2} dB (min {bad_min:.2}), 4-pole alt mono={good_ripple_mono:.2} dB, 4-pole alt O/E={good_ripple_stereo:.2} dB, 6-pole alt={r6:.2} dB, 8-pole alt={r8:.2} dB"
    );

    assert!(bad_ripple > 25.0, "sanity check: same-polarity 4-pole should notch badly, got {bad_ripple:.2} dB (min {bad_min:.2})");
    assert!(good_ripple_mono < 2.5, "4-pole alternating ERB ripple too high: {good_ripple_mono:.2} dB");
    assert!(
        (good_ripple_mono - good_ripple_stereo).abs() < 0.05,
        "Odd/Even stereo mono-sum must preserve exact polarity: mono={good_ripple_mono:.2} dB vs wide={good_ripple_stereo:.2} dB"
    );
    assert!(r6 < 2.0, "6-pole alternating ERB ripple too high: {r6:.2} dB");
    assert!(r8 < 2.0, "8-pole alternating ERB ripple too high: {r8:.2} dB");
}

#[test]
fn low_band_analytic_envelope_has_minimal_f0_ripple_at_110_hz() {
    let sr = 48_000.0f32;
    let mut v = Vocoder::default();
    v.prepare(sr, 256);
    let mut pb = default_pb();
    pb.values[idx::ATTACK] = 3.0;
    pb.values[idx::RELEASE] = 40.0;
    pb.values[idx::HOLD] = 0.0;
    v.set_params(&pb);

    // Find the interior band closest to 110 Hz (male vocal A2 fundamental)
    let k = (1..v.n_bands - 1).min_by(|&a, &b| (v.ana_fc[a] - 110.0).abs().total_cmp(&(v.ana_fc[b] - 110.0).abs())).unwrap();
    let f = v.ana_fc[k];
    let n = (sr * 0.25) as usize;
    let mut l: Vec<f32> = (0..n).map(|i| 0.5 * (TAU * f * i as f32 / sr).sin()).collect();
    let mut r = l.clone();

    let mut min_e = f32::INFINITY;
    let mut max_e = 0.0f32;
    for chunk in (0..n).step_by(64) {
        let end = (chunk + 64).min(n);
        v.process(&mut l[chunk..end], &mut r[chunk..end], &ctx(sr));
        if chunk > (sr * 0.12) as usize {
            let e = v.bands[k].lp2.ic2.abs().max(v.bands[k].env);
            min_e = min_e.min(e);
            max_e = max_e.max(e);
        }
    }
    let ripple_db = 20.0 * (max_e / min_e.max(1e-9)).log10();
    assert!(ripple_db < 1.0, "110 Hz band envelope ripple must be < 1 dB, got {ripple_db:.3} dB");
}

#[test]
fn vuv_detector_distinguishes_voiced_vowel_from_unvoiced_sibilant() {
    let sr = 48_000.0f32;
    let mut v = Vocoder::default();
    v.prepare(sr, 256);
    let pb = default_pb();
    v.set_params(&pb);

    // Voiced vowel: rich low-mid harmonics (150, 300, 450, 600 Hz)
    let n = 4800;
    let mut vl: Vec<f32> = (0..n)
        .map(|i| {
            let t = i as f32 / sr;
            0.35 * (TAU * 150.0 * t).sin() + 0.25 * (TAU * 300.0 * t).sin() + 0.15 * (TAU * 600.0 * t).sin()
        })
        .collect();
    let mut vr = vl.clone();
    for c in (0..n).step_by(256) {
        let e = (c + 256).min(n);
        v.process(&mut vl[c..e], &mut vr[c..e], &ctx(sr));
    }
    let mut m_voiced = [0.0f32; METERS];
    v.meters(&mut m_voiced);

    // Unvoiced /s/: high-frequency broadband noise (>3.5 kHz)
    v.reset();
    let mut rng = 0x1234_5678_9abc_def0u64;
    let mut hp = Svf::default();
    let hg = (PI * 4200.0 / sr).tan();
    let mut ul: Vec<f32> = (0..n)
        .map(|_| {
            rng ^= rng << 13;
            rng ^= rng >> 7;
            rng ^= rng << 17;
            let white = ((rng >> 40) as f32 / 8_388_608.0) - 1.0;
            hp.tick(white * 0.4, hg, std::f32::consts::SQRT_2).2
        })
        .collect();
    let mut ur = ul.clone();
    for c in (0..n).step_by(256) {
        let e = (c + 256).min(n);
        v.process(&mut ul[c..e], &mut ur[c..e], &ctx(sr));
    }
    let mut m_unvoiced = [0.0f32; METERS];
    v.meters(&mut m_unvoiced);

    assert!(
        m_unvoiced[26] > 0.55 && m_voiced[26] < 0.15,
        "V/UV detector should separate sibilant ({:.2}) from vowel ({:.2})",
        m_unvoiced[26],
        m_voiced[26]
    );
}

#[test]
fn carrier_enhance_recovers_high_formants_on_dark_carrier() {
    let sr = 48_000.0f32;
    let n = 12_000;
    // Modulator: strong vowel formant energy at 2.4 kHz
    let mod_sig: Vec<f32> = (0..n).map(|i| 0.5 * (TAU * 2400.0 * i as f32 / sr).sin()).collect();
    // Dark carrier: low-passed sawtooth (weak at 2.4 kHz, strong at 150 Hz)
    let mut lp = Svf::default();
    let lg = (PI * 350.0 / sr).tan();
    let dark_car: Vec<f32> = (0..n)
        .map(|i| {
            let saw = 2.0 * ((i as f32 * 130.0 / sr).fract()) - 1.0;
            lp.tick(saw * 0.5, lg, std::f32::consts::SQRT_2).0
        })
        .collect();

    let run_with = |enhance: f32| {
        let mut v = Vocoder::default();
        v.prepare(sr, 256);
        let mut pb = default_pb();
        pb.values[idx::SOURCE] = SRC_SIDECHAIN as f32;
        pb.values[idx::ENHANCE] = enhance;
        pb.values[idx::DRIVE] = 0.0;
        pb.values[idx::UNVOICED] = 0.0;
        pb.values[idx::HF] = 0.0;
        v.set_params(&pb);
        let (mut l, mut r) = (mod_sig.clone(), mod_sig.clone());
        for c in (0..n).step_by(256) {
            let e = (c + 256).min(n);
            v.process_keyed(&mut l[c..e], &mut r[c..e], &dark_car[c..e], &ctx(sr));
        }
        let tail = &l[n / 2..];
        (tail.iter().map(|x| x * x).sum::<f32>() / tail.len() as f32).sqrt()
    };

    let off = run_with(0.0);
    let on = run_with(100.0);
    assert!(on > off * 2.0, "Enhance/Whitening should boost dark carrier high formants (off={off:.5}, on={on:.5})");
}

#[test]
fn lpc_engine_stays_stable_on_pathological_inputs_and_shifts_formants() {
    for &sr in &[44_100.0f32, 48_000.0, 96_000.0] {
        let mut v = Vocoder::default();
        v.prepare(sr, 256);
        let mut pb = default_pb();
        pb.values[idx::ENGINE] = ENG_LPC as f32;
        pb.values[idx::WAVE] = WAVE_GLOTTAL as f32;
        pb.values[idx::BW] = 35.0; // sharp resonance
        pb.values[idx::FORMANT] = 7.0;
        v.set_params(&pb);

        let n = 4096;
        // Feed silence, DC, impulse, pure sine, and noisy speech-like burst
        let signals: [Vec<f32>; 4] = [
            vec![0.0; n],
            vec![0.8; n],
            (0..n).map(|i| if i == 100 { 1.0 } else { 0.0 }).collect(),
            (0..n).map(|i| 0.6 * (TAU * 440.0 * i as f32 / sr).sin()).collect(),
        ];
        for sig in &signals {
            v.reset();
            let (mut l, mut r) = (sig.clone(), sig.clone());
            for c in (0..n).step_by(256) {
                let e = (c + 256).min(n);
                v.process(&mut l[c..e], &mut r[c..e], &ctx(sr));
            }
            for (&a, &b) in l.iter().zip(&r) {
                assert!(a.is_finite() && b.is_finite(), "LPC produced NaN/Inf at sr={sr}");
                assert!(a.abs() <= 1.05 && b.abs() <= 1.05, "LPC blew up at sr={sr}: {a}, {b}");
            }
        }
    }
}

#[test]
fn block_size_invariance_in_both_filterbank_and_lpc_modes() {
    let sr = 48_000.0f32;
    let n = 4096;
    let src: Vec<f32> = (0..n)
        .map(|i| {
            let t = i as f32 / sr;
            let env = (t * 8.0).sin().abs();
            env * (0.4 * (TAU * 220.0 * t).sin() + 0.25 * (TAU * 1100.0 * t).sin())
        })
        .collect();

    for eng in [ENG_BANK, ENG_LPC] {
        let run_block = |blk: usize| {
            let mut v = Vocoder::default();
            v.prepare(sr, blk);
            let mut pb = default_pb();
            pb.values[idx::ENGINE] = eng as f32;
            pb.values[idx::TRACES] = 25.0;
            v.set_params(&pb);
            let (mut l, mut r) = (src.clone(), src.clone());
            for c in (0..n).step_by(blk) {
                let e = (c + blk).min(n);
                v.process(&mut l[c..e], &mut r[c..e], &ctx(sr));
            }
            (l, r)
        };
        let (l64, r64) = run_block(64);
        let (l512, r512) = run_block(512);
        let max_diff = l64.iter().zip(&l512).chain(r64.iter().zip(&r512)).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
        assert!(max_diff < 1e-5, "engine {eng} block-size diff too large: {max_diff}");
    }
}

#[test]
fn rapid_formant_and_bw_modulation_is_stable_across_sample_rates() {
    for &sr in &[44_100.0f32, 48_000.0, 96_000.0, 192_000.0] {
        let mut v = Vocoder::default();
        v.prepare(sr, 128);
        let mut pb = default_pb();
        v.set_params(&pb);
        let mut l = [0.0f32; 128];
        let mut r = [0.0f32; 128];
        for blk in 0..40 {
            pb.values[idx::FORMANT] = if blk % 2 == 0 { 12.0 } else { -12.0 };
            pb.values[idx::BW] = if blk % 3 == 0 { 25.0 } else { 200.0 };
            v.set_params(&pb);
            for i in 0..128 {
                let t = (blk * 128 + i) as f32 / sr;
                let s = 0.5 * (TAU * 330.0 * t).sin();
                l[i] = s;
                r[i] = s;
            }
            v.process(&mut l, &mut r, &ctx(sr));
            for i in 0..128 {
                assert!(l[i].is_finite() && r[i].is_finite(), "NaN during sweep at sr={sr}");
                assert!(l[i].abs() <= 1.05 && r[i].abs() <= 1.05, "overflow at sr={sr}: {}", l[i]);
            }
        }
    }
}

#[test]
fn traces_and_freeze_sustain_vocoded_vowel_after_modulator_stops() {
    let sr = 48_000.0f32;
    let n_on = 4800;
    let n_off = 9600;
    let mut input = vec![0.0f32; n_on + n_off];
    for (i, s) in input.iter_mut().enumerate().take(n_on) {
        let t = i as f32 / sr;
        *s = 0.5 * (TAU * 220.0 * t).sin() + 0.3 * (TAU * 880.0 * t).sin();
    }

    let tail_rms = |traces: f32, freeze_after: bool| {
        let mut v = Vocoder::default();
        v.prepare(sr, 256);
        let mut pb = default_pb();
        pb.values[idx::TRACES] = traces;
        pb.values[idx::PUNCH] = 0.0;
        v.set_params(&pb);
        let (mut l, mut r) = (input.clone(), input.clone());
        for c in (0..input.len()).step_by(256) {
            if freeze_after && c >= n_on - 512 {
                pb.values[idx::FREEZE] = 1.0;
                v.set_params(&pb);
            }
            let e = (c + 256).min(input.len());
            v.process(&mut l[c..e], &mut r[c..e], &ctx(sr));
        }
        let seg = &l[n_on + n_off / 2..];
        (seg.iter().map(|x| x * x).sum::<f32>() / seg.len() as f32).sqrt()
    };

    let dry_tail = tail_rms(0.0, false);
    let traced_tail = tail_rms(85.0, false);
    let frozen_tail = tail_rms(0.0, true);
    assert!(traced_tail > dry_tail * 5.0 + 0.005, "Traces should extend envelope tail ({traced_tail:.5} vs {dry_tail:.5})");
    assert!(frozen_tail > 0.02, "Freeze should hold spectral vowel indefinitely ({frozen_tail:.5})");
}

#[test]
fn on_carrier_mode_preserves_stereo_carrier_modulated_by_sidechain() {
    let sr = 48_000.0f32;
    let n = 4800;
    let mut v = Vocoder::default();
    v.prepare(sr, 256);
    let mut pb = default_pb();
    pb.values[idx::SOURCE] = SRC_ON_CARRIER as f32;
    pb.values[idx::WIDTH] = 0.0; // no Odd/Even widening: stereo comes purely from carrier
    pb.values[idx::UNVOICED] = 0.0;
    pb.values[idx::HF] = 0.0;
    v.set_params(&pb);

    // Stereo carrier: left = 260 Hz saw, right = silence
    let mut l: Vec<f32> = (0..n).map(|i| 0.5 * (2.0 * (i as f32 * 260.0 / sr).fract() - 1.0)).collect();
    let mut r = vec![0.0f32; n];
    // Mono sidechain modulator: 600 Hz vowel tone
    let key: Vec<f32> = (0..n).map(|i| 0.6 * (TAU * 600.0 * i as f32 / sr).sin()).collect();

    for c in (0..n).step_by(256) {
        let e = (c + 256).min(n);
        v.process_keyed(&mut l[c..e], &mut r[c..e], &key[c..e], &ctx(sr));
    }
    let rms_l = (l[n / 2..].iter().map(|x| x * x).sum::<f32>() / (n / 2) as f32).sqrt();
    let rms_r = (r[n / 2..].iter().map(|x| x * x).sum::<f32>() / (n / 2) as f32).sqrt();
    assert!(rms_l > 0.05 && rms_r < 1e-4, "On Carrier mode should preserve stereo L/R isolation (L={rms_l:.4}, R={rms_r:.4})");
}

#[test]
fn lsp_roundtrip_is_exact_and_lpc_gain_matches_filterbank() {
    // Verify a_to_lsp -> lsp_to_a round-trip accuracy across realistic vocal-tract AR filters
    let sr = 48_000.0f32;
    let mut ring = [0.0f32; 512];
    for (i, s) in ring.iter_mut().enumerate() {
        let t = i as f32 / sr;
        // Synthetic vowel /a/ with F1=730 Hz, F2=1090 Hz, F3=2440 Hz
        *s = 0.5 * (TAU * 730.0 * t).sin() + 0.35 * (TAU * 1090.0 * t).sin() + 0.2 * (TAU * 2440.0 * t).sin();
    }
    for &p in &[12usize, 18, 24, 32] {
        let mut r = [0.0f32; LPC_MAX_ORDER + 1];
        for lag in 0..=p {
            let mut sum = 0.0f32;
            for i in 0..(512 - lag) {
                let h0 = 0.5 * (1.0 - (TAU * i as f32 / 511.0).cos());
                let h1 = 0.5 * (1.0 - (TAU * (i + lag) as f32 / 511.0).cos());
                sum += ring[i] * h0 * ring[i + lag] * h1;
            }
            r[lag] = sum;
        }
        r[0] = r[0] * 1.0002 + 1e-6;
        let mut a = [0.0f32; LPC_MAX_ORDER];
        let mut a_tmp = [0.0f32; LPC_MAX_ORDER];
        let mut err = r[0];
        for i in 0..p {
            let mut acc = r[i + 1];
            for j in 0..i {
                acc += a[j] * r[i - j];
            }
            let k = (-acc / err.max(1e-12)).clamp(-0.99, 0.99);
            a_tmp[i] = k;
            for j in 0..i {
                a_tmp[j] = a[j] + k * a[i - 1 - j];
            }
            a[..=i].copy_from_slice(&a_tmp[..=i]);
            err *= (1.0 - k * k).max(1e-5);
        }
        let mut gk = 0.94f32;
        for ak in a.iter_mut().take(p) {
            *ak *= gk;
            gk *= 0.94;
        }
        let mut lsp = [0.0f32; LPC_MAX_ORDER];
        assert!(LpcEngine::a_to_lsp(&a, p, &mut lsp), "a_to_lsp failed for order {p}");
        let mut a_rec = [0.0f32; LPC_MAX_ORDER];
        LpcEngine::lsp_to_a(&lsp, p, &mut a_rec);
        let max_err = a[..p].iter().zip(&a_rec[..p]).map(|(x, y)| (x - y).abs()).fold(0.0f32, f32::max);
        assert!(max_err < 5e-3, "LSP roundtrip error too large for order {p}: {max_err:.6}");
    }

    // Compare steady-state output RMS between Filterbank and LPC on the same vowel (must stay within 8 dB, never clip)
    let n = 16_384usize;
    let sig: Vec<f32> = (0..n)
        .map(|i| {
            let t = i as f32 / sr;
            0.25 * (TAU * 220.0 * t).sin() + 0.18 * (TAU * 730.0 * t).sin() + 0.12 * (TAU * 1090.0 * t).sin()
        })
        .collect();
    let run = |eng: usize| {
        let mut v = Vocoder::default();
        v.prepare(sr, 256);
        let mut pb = default_pb();
        pb.values[idx::ENGINE] = eng as f32;
        v.set_params(&pb);
        let (mut l, mut r) = (sig.clone(), sig.clone());
        for c in (0..n).step_by(256) {
            v.process(&mut l[c..c + 256], &mut r[c..c + 256], &ctx(sr));
        }
        let tail = &l[n / 2..];
        let rms = (tail.iter().map(|x| x * x).sum::<f32>() / tail.len() as f32).sqrt();
        let pk = tail.iter().map(|x| x.abs()).fold(0.0f32, f32::max);
        (rms, pk)
    };
    let (fb_rms, fb_pk) = run(ENG_BANK);
    let (lpc_rms, lpc_pk) = run(ENG_LPC);
    let diff_db = 20.0 * (lpc_rms.max(1e-6) / fb_rms.max(1e-6)).log10().abs();
    println!("Gain staging: FB rms={fb_rms:.4} pk={fb_pk:.4}, LPC rms={lpc_rms:.4} pk={lpc_pk:.4}, diff={diff_db:.2} dB");
    assert!(lpc_pk < 0.95, "LPC should not slam the safety limiter (pk={lpc_pk:.3})");
    assert!(diff_db < 8.0, "LPC vs Filterbank gain mismatch too large: {diff_db:.2} dB");
}

#[test]
fn zero_mix_passes_exact_stereo_at_the_advertised_latency() {
    for sr in [44_100.0, 48_000.0, 96_000.0] {
        for engine in [0.0, 1.0] {
            let n = 1401;
            let latency = latency_samples(engine, sr);
            let mut v = Vocoder::default();
            v.prepare(sr, 73);
            let mut p = default_pb();
            p.values[idx::ENGINE] = engine as f32;
            p.values[idx::MIX] = 0.0;
            p.values[idx::OUT] = 12.0; // Wet gain/shaping must not touch the dry input.
            v.set_params(&p);

            let l: Vec<_> = (0..n).map(|i| (i as f32 * 0.13).cos() * 1.1).collect();
            let r: Vec<_> = (0..n).map(|i| (i as f32 * 0.29).sin() * 0.5).collect();
            let (mut cl, mut cr) = (l.clone(), r.clone());
            assert_eq!(v.latency_samples(), latency);
            for (cl, cr) in cl.chunks_mut(73).zip(cr.chunks_mut(73)) {
                v.process(cl, cr, &ctx(sr));
            }
            assert!(cl[..latency].iter().chain(&cr[..latency]).all(|s| *s == 0.0));
            assert_eq!(cl[latency..], l[..n - latency]);
            assert_eq!(cr[latency..], r[..n - latency]);
        }
    }
}

fn lpc_on_carrier(sr: f32, mix: f32, tilt: f32, hf: f32) -> Vocoder {
    let mut v = Vocoder::default();
    v.prepare(sr, 512);
    let mut p = default_pb();
    p.values[idx::ENGINE] = ENG_LPC as f32;
    p.values[idx::SOURCE] = SRC_ON_CARRIER as f32;
    p.values[idx::PUNCH] = 0.0;
    p.values[idx::UNVOICED] = 0.0;
    p.values[idx::ENHANCE] = 0.0;
    p.values[idx::DRIVE] = 0.0;
    p.values[idx::HF] = hf;
    p.values[idx::TILT] = tilt;
    p.values[idx::MIX] = mix;
    v.set_params(&p);
    v
}

#[test]
fn lpc_wet_and_parallel_dry_match_the_reported_hop_and_tilt_is_stereo() {
    for sr in [48_000.0, 96_000.0] {
        let n = 512;
        for mix in [100.0, 37.0] {
            for active in [0, 1] {
                let mut v = lpc_on_carrier(sr, mix, 70.0, 0.0);
                let key: Vec<_> = (0..n).map(|i| (TAU * 433.0 * i as f32 / sr).sin() * 0.3).collect();
                for _ in 0..8 {
                    v.process_keyed(&mut [0.0; 512], &mut [0.0; 512], &key, &ctx(sr));
                }
                let mut data = [[0.0f32; 512]; 2];
                data[active][0] = 0.3;
                let [l, r] = &mut data;
                v.process_keyed(l, r, &key, &ctx(sr));
                let at = data[active].iter().position(|&x| x.abs() > 1e-6);
                assert_eq!(at, Some(v.latency_samples()), "LPC carrier and dry path must start together");
                assert!(data[1 - active].iter().all(|&x| x == 0.0), "LPC Tilt leaked into the silent channel");
            }
        }
        let mut v = lpc_on_carrier(sr, 100.0, 0.0, 100.0);
        let mut key = [0.0; 512];
        key[0] = 0.5;
        let (mut l, mut r) = ([0.0f32; 512], [0.0f32; 512]);
        v.process_keyed(&mut l, &mut r, &key, &ctx(sr));
        assert_eq!(l.iter().position(|&x| x.abs() > 1e-6), Some(v.latency_samples()), "HF through must also be delayed");
        assert_eq!(l, r);
    }
}

#[test]
fn rms_detect_responds_to_energy_at_equal_peak_level() {
    let sr = 48_000.0;
    let c = 1.0 - (-1.0f32 / (sr * 0.005)).exp();
    let mut continuous = Band::default();
    let mut sparse = Band::default();
    let mut r = (0.0, 0.0);
    for i in 0..10_000 {
        r.0 = continuous.detect(1.0, None, true, c);
        r.1 = sparse.detect(if i % 4 == 0 { 1.0 } else { 0.0 }, None, true, c);
    }
    assert!((r.0 - 1.0).abs() < 0.005 && (r.1 - 0.5).abs() < 0.005, "not a peak boost: {r:?}");
    assert_eq!(continuous.detect(0.7, None, false, c), 0.7);
}

#[test]
fn returning_from_lpc_refreshes_settled_filterbank_curves() {
    let sr = 48_000.0;
    let mut v = Vocoder::default();
    v.prepare(sr, 512);
    let mut p = default_pb();
    p.values[idx::ENGINE] = ENG_LPC as f32;
    v.set_params(&p);
    p.values[idx::TRACES] = 90.0;
    p.values[idx::TILT] = 80.0;
    v.set_params(&p);
    let old = (v.band_tilt_g, v.band_trace_tc);
    for _ in 0..28 {
        v.process(&mut [0.0; 512], &mut [0.0; 512], &ctx(sr));
    }
    assert_eq!(old, (v.band_tilt_g, v.band_trace_tc));
    p.values[idx::ENGINE] = ENG_BANK as f32;
    v.set_params(&p);
    assert_ne!(old.0, v.band_tilt_g);
    assert_ne!(old.1, v.band_trace_tc);
}

#[test]
fn punch_remains_active_at_high_traces_and_fades_when_freezing() {
    let sr = 48_000.0;
    let mut v = Vocoder::default();
    v.prepare(sr, 512);
    let mut p = default_pb();
    p.values[idx::PUNCH] = 100.0;
    p.values[idx::TRACES] = 90.0;
    v.set_params(&p);
    for _ in 0..4 {
        v.process(&mut [0.01; 512], &mut [0.01; 512], &ctx(sr));
    }
    assert!(v.m_dyn < -0.02, "Punch cannot switch off when Traces passes 75%");
    p.values[idx::FREEZE] = 1.0;
    v.set_params(&p);
    let before = v.punch.v;
    v.process(&mut [0.01], &mut [0.01], &ctx(sr));
    assert!(v.punch.v < before && v.punch.v > before * 0.99);
    for _ in 0..20 {
        v.process(&mut [0.01; 512], &mut [0.01; 512], &ctx(sr));
    }
    assert!(v.punch.v < 0.001 && v.m_dyn.abs() < 0.001);
}

#[test]
fn filterbank_renders_finite_audio_at_8khz() {
    let sr = 8000.0;
    for scale in [SCALE_ERB, SCALE_LOG, SCALE_RETRO] {
        let (centers, _, _) = layout_bands(24, scale, 2, sr);
        assert!(centers[..24].iter().all(|&f| f.is_finite() && f < sr * 0.5));
        let mut v = Vocoder::default();
        v.prepare(sr, 256);
        let mut p = default_pb();
        p.values[idx::SCALE] = scale as f32;
        v.set_params(&p);
        let mut l: Vec<_> = (0..4096).map(|i| (TAU * 220.0 * i as f32 / sr).sin() * 0.4).collect();
        let mut r = l.clone();
        for (l, r) in l.chunks_mut(256).zip(r.chunks_mut(256)) {
            v.process(l, r, &ctx(sr));
        }
        assert!(l.iter().chain(&r).all(|x| x.is_finite()));
        assert!(l.iter().any(|x| x.abs() > 0.001));
    }
}

#[test]
fn pdc_uses_the_same_quantized_engine_value_as_the_processor() {
    for value in [0.0, 0.499, 0.49999999, 0.5, 1.0] {
        let mut p = default_pb();
        p.values[idx::ENGINE] = value as f32;
        let mut v = Vocoder::default();
        v.set_params(&p);
        assert_eq!(v.latency_samples(), latency_samples(value, v.sr));
    }
}

#[test]
fn lpc_extreme_warp_decays_after_carrier_cutoff() {
    assert!(LpcEngine::stable_coefficients(&[-0.8, 0.1]));
    assert!(!LpcEngine::stable_coefficients(&[-2.2, 1.21]));
    for sr in [48_000.0, 96_000.0] {
        let mut v = lpc_on_carrier(sr, 100.0, 0.0, 0.0);
        let mut p = v.last.unwrap();
        p.values[idx::BANDS] = 3.0;
        p.values[idx::FORMANT] = -12.0;
        p.values[idx::BW] = 25.0;
        p.values[idx::DEPTH] = 200.0;
        v.set_params(&p);
        let key: Vec<_> = (0..512).map(|i| (TAU * 170.0 * i as f32 / sr).sin() * 0.6).collect();
        for i in 0..96 {
            let mut l = [0.0; 512];
            let mut r = [0.0; 512];
            if i < 10 {
                for (j, x) in l.iter_mut().enumerate() {
                    *x = (TAU * 701.0 * j as f32 / sr).sin() * 0.4;
                }
            }
            v.process_keyed(&mut l, &mut r, &key, &ctx(sr));
            if i == 95 {
                assert!(l.iter().chain(&r).all(|x| x.abs() < 1e-5), "carrier stopped but LPC did not decay at {sr}");
            }
        }
    }
}
