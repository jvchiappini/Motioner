//! Deterministic audio effects: dry-path equality, impulse shapes, meters and
//! export/preview range equality (D-0068).

#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    clippy::float_cmp
)]

use std::collections::HashSet;

use motioner_core::{
    Animatable, AudioContent, AudioEffect, AudioEffectKind, Color, Composition, Document,
    FrameRate, NodeContent,
};
use motioner_io::{
    mix_document, mix_document_metered, process_chain, AudioMeters, AudioPcm, AudioStore,
    EffectChainState, SAMPLE_RATE,
};

fn document() -> Document {
    let composition = Composition::new(
        "Audio effects",
        100,
        100,
        FrameRate::new(60, 1).expect("frame rate"),
        600,
        Color::BLACK,
    )
    .expect("composition");
    Document::new(composition)
}

fn tone(store: &mut AudioStore, key: &str) {
    let samples = (0..SAMPLE_RATE as usize)
        .flat_map(|index| {
            #[allow(clippy::cast_precision_loss)]
            let value = (index as f32 / 48.0).sin() * 0.4;
            [value, -0.5 * value]
        })
        .collect();
    store.insert(
        key,
        std::sync::Arc::new(AudioPcm {
            samples,
            sample_rate: SAMPLE_RATE,
        }),
    );
}

fn reverb_with(wet: f64, pre_delay: f64, room_size: f64, damping: f64) -> AudioEffect {
    let mut effect = AudioEffect::new(AudioEffectKind::Reverb);
    let AudioEffect::Reverb(reverb) = &mut effect else {
        unreachable!("the reverb kind builds a reverb");
    };
    reverb.wet.set_value(wet);
    reverb.pre_delay.set_value(pre_delay);
    reverb.room_size.set_value(room_size);
    reverb.damping.set_value(damping);
    effect
}

#[test]
fn the_low_shelf_impulse_response_is_pinned() {
    let mut effect = AudioEffect::new(AudioEffectKind::Eq);
    let AudioEffect::Eq(eq) = &mut effect else {
        unreachable!("the eq kind builds an eq");
    };
    eq.low_gain.set_value(6.0);
    eq.low_freq.set_value(200.0);

    let mut buffer = [0.0_f32; 2 * 8];
    buffer[0] = 1.0;
    buffer[1] = 1.0;
    let mut state = EffectChainState::new();
    process_chain(&[effect], 60.0, 0, &mut state, &mut buffer);

    // The first samples of the +6 dB, 200 Hz low shelf at 48 kHz.
    let expected = [
        1.006_445_6,
        0.012_928_132,
        0.012_997_853,
        0.013_059_225,
        0.013_112_475,
        0.013_157_827,
        0.013_195_502,
        0.013_225_717,
    ];
    for (index, value) in expected.iter().enumerate() {
        assert!(
            (buffer[index * 2] - value).abs() < 1e-5,
            "sample {index}: {} != {value}",
            buffer[index * 2]
        );
        assert!(
            (buffer[index * 2 + 1] - value).abs() < 1e-5,
            "right sample {index}: {} != {value}",
            buffer[index * 2 + 1]
        );
    }
}

#[test]
fn the_compressor_step_response_is_pinned() {
    let mut effect = AudioEffect::new(AudioEffectKind::Compressor);
    let AudioEffect::Compressor(compressor) = &mut effect else {
        unreachable!("the compressor kind builds a compressor");
    };
    compressor.threshold.set_value(-20.0);
    compressor.ratio.set_value(4.0);
    compressor.attack.set_value(0.1);
    compressor.release.set_value(1_000.0);
    compressor.knee.set_value(0.0);
    compressor.makeup.set_value(0.0);

    let mut buffer = vec![0.5_f32; 2 * 4_801];
    let mut state = EffectChainState::new();
    process_chain(&[effect], 60.0, 0, &mut state, &mut buffer);

    // A 0.5 step is -6.02 dB; threshold -20 and ratio 4 reduce it by 10.5 dB
    // once the 0.1 ms attack settles.
    for (index, expected) in [(0, 0.398_457), (1, 0.331_386), (10, 0.168_943)] {
        assert!(
            (buffer[index * 2] - expected).abs() < 1e-5,
            "sample {index}: {} != {expected}",
            buffer[index * 2]
        );
    }
    assert!((buffer[4_800 * 2] - 0.149_535).abs() < 1e-4);
}

#[test]
fn the_reverb_impulse_response_is_pinned() {
    let effect = reverb_with(1.0, 0.0, 0.0, 0.0);
    let mut buffer = vec![0.0_f32; 2 * 2_000];
    buffer[0] = 1.0;
    buffer[1] = 1.0;
    let mut state = EffectChainState::new();
    process_chain(&[effect], 60.0, 0, &mut state, &mut buffer);

    // The first comb on the left is 1116 samples long; the right channel is
    // spread by 23 samples.  Before that the wet path is exactly silent.
    assert!(buffer[..1_116 * 2].iter().all(|sample| *sample == 0.0));
    assert!((buffer[1_116 * 2] - 0.003_75).abs() < 1e-6);
    assert_eq!(buffer[1_116 * 2 + 1], 0.0);
    assert!((buffer[1_139 * 2 + 1] - 0.003_75).abs() < 1e-6);
}

#[test]
fn a_flat_eq_is_bit_exact() {
    let effect = AudioEffect::new(AudioEffectKind::Eq);
    let mut buffer = [0.0_f32; 64];
    for (index, sample) in buffer.iter_mut().enumerate() {
        #[allow(clippy::cast_precision_loss)]
        {
            *sample = (index as f32 / 8.0).sin() * 0.5;
        }
    }
    let expected = buffer;
    let mut state = EffectChainState::new();
    process_chain(&[effect], 60.0, 0, &mut state, &mut buffer);
    assert_eq!(buffer, expected, "0 dB on every band passes the signal");
}

#[test]
fn the_compressor_reduces_above_threshold_and_recovers() {
    let mut effect = AudioEffect::new(AudioEffectKind::Compressor);
    let AudioEffect::Compressor(compressor) = &mut effect else {
        unreachable!("the compressor kind builds a compressor");
    };
    compressor.threshold.set_value(-20.0);
    compressor.ratio.set_value(4.0);
    compressor.attack.set_value(0.1);
    compressor.release.set_value(1_000.0);
    compressor.knee.set_value(0.0);
    compressor.makeup.set_value(0.0);

    let mut buffer = vec![0.5_f32; 2 * 4_800];
    let mut state = EffectChainState::new();
    process_chain(&[effect], 60.0, 0, &mut state, &mut buffer);
    // 0.5 is -6.02 dB; with threshold -20 and ratio 4 the reduction is
    // 14.02 * 0.75 = 10.5 dB, so the output settles near 0.149.
    let settled = buffer[buffer.len() - 1];
    assert!(
        (settled - 0.149).abs() < 0.005,
        "expected about 0.149 after the attack, got {settled}"
    );
}

#[test]
fn reverb_pre_delay_keeps_the_first_samples_silent() {
    let effect = reverb_with(1.0, 250.0, 0.0, 0.0);
    let mut buffer = vec![0.0_f32; 2 * 20_000];
    buffer[0] = 1.0;
    buffer[1] = 1.0;
    let mut state = EffectChainState::new();
    process_chain(&[effect], 60.0, 0, &mut state, &mut buffer);
    let delay = (SAMPLE_RATE as usize) / 4; // 250 ms
    assert!(
        buffer[..delay * 2].iter().all(|sample| *sample == 0.0),
        "nothing may leave the wet path before the pre-delay"
    );
    assert!(
        buffer[delay * 2..].iter().any(|sample| *sample != 0.0),
        "the impulse must reach the reverb after the pre-delay"
    );
}

#[test]
fn the_reverb_tail_settles_to_exact_silence() {
    let effect = reverb_with(1.0, 0.0, 0.0, 0.0);
    let mut buffer = vec![0.0_f32; 2 * 400_000];
    buffer[0] = 1.0;
    buffer[1] = 1.0;
    let mut state = EffectChainState::new();
    process_chain(&[effect], 60.0, 0, &mut state, &mut buffer);
    assert!(
        buffer.iter().all(|sample| sample.is_finite()),
        "the reverb must never produce NaN or infinity"
    );
    assert!(
        buffer[buffer.len() - 4_096..]
            .iter()
            .all(|sample| *sample == 0.0),
        "denormals are flushed and the tail reaches exact zero"
    );
}

/// The pre-effect mixer, copied verbatim to pin the dry path.
#[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)]
fn legacy_mix(document: &Document, store: &AudioStore, from_sample: u64, count: usize) -> Vec<f32> {
    let mut out = vec![0.0_f32; count * motioner_io::CHANNELS];
    let rate = document.composition().frame_rate().as_f64();
    for node in document.nodes() {
        let pan_enabled = matches!(node.content(), NodeContent::Audio(_));
        let (source, start, in_point, out_point, gain, pan, fade_in, fade_out, speed) =
            match node.content() {
                NodeContent::Audio(audio) => (
                    audio.source.as_str(),
                    audio.start,
                    motioner_eval::sample_at(&audio.in_point, 0.0),
                    motioner_eval::sample_at(&audio.out_point, 0.0),
                    &audio.gain,
                    &audio.pan,
                    audio.fade_in.max(0.0),
                    audio.fade_out.max(0.0),
                    1.0,
                ),
                NodeContent::Video(video) => (
                    video.source.as_str(),
                    video.start,
                    motioner_eval::sample_at(&video.in_point, 0.0),
                    motioner_eval::sample_at(&video.out_point, 0.0),
                    &video.gain,
                    &video.gain,
                    0.0,
                    0.0,
                    video.speed.max(0.001),
                ),
                _ => continue,
            };
        if !node.is_visible() {
            continue;
        }
        let Some(pcm) = store.get(source) else {
            continue;
        };
        let start_seconds = start as f64 / rate;
        let source_length = if out_point > in_point {
            out_point - in_point
        } else {
            (pcm.duration() - in_point).max(0.0)
        };
        let clip_end = start_seconds + source_length / speed;
        let pcm_frames = pcm.frames();
        for index in 0..count {
            let sample = from_sample + index as u64;
            let time = sample as f64 / f64::from(SAMPLE_RATE);
            if time < start_seconds || time >= clip_end {
                continue;
            }
            let local = (time - start_seconds) * speed + in_point;
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let frame = (local * f64::from(pcm.sample_rate)).floor() as usize;
            if frame >= pcm_frames {
                continue;
            }
            let mut fade = 1.0_f64;
            if fade_in > 0.0 {
                fade = fade.min((time - start_seconds) / fade_in);
            }
            if fade_out > 0.0 {
                fade = fade.min((clip_end - time) / fade_out);
            }
            fade = fade.clamp(0.0, 1.0);
            let composition_frame = time * rate;
            let gain = motioner_eval::sample_at(gain, composition_frame).max(0.0);
            let pan = if pan_enabled {
                motioner_eval::sample_at(pan, composition_frame).clamp(-1.0, 1.0)
            } else {
                0.0
            };
            let angle = (pan + 1.0) * std::f64::consts::FRAC_PI_4;
            let left = angle.cos();
            let right = angle.sin();
            let amplitude = (gain * fade) as f32;
            let base = frame * motioner_io::CHANNELS;
            out[index * motioner_io::CHANNELS] += pcm.samples[base] * amplitude * left as f32;
            out[index * motioner_io::CHANNELS + 1] +=
                pcm.samples[base + 1] * amplitude * right as f32;
        }
    }
    out
}

#[test]
fn a_document_without_effects_mixes_bit_identically() {
    let mut document = document();
    let mut first = AudioContent::new("tone.wav", 0);
    first.pan = Animatable::new(-0.3);
    first.gain = Animatable::new(0.8);
    first.fade_in = 0.1;
    document
        .add_node(NodeContent::Audio(first))
        .expect("first clip");
    let mut second = AudioContent::new("tone.wav", 10);
    second.pan = Animatable::new(0.5);
    second.fade_out = 0.2;
    document
        .add_node(NodeContent::Audio(second))
        .expect("second clip");

    let mut store = AudioStore::default();
    tone(&mut store, "tone.wav");
    let actual = mix_document(&document, &store, 0, 8_192, &HashSet::new());
    let expected = legacy_mix(&document, &store, 0, 8_192);
    assert_eq!(actual, expected, "the dry path is preserved bit for bit");
}

#[test]
fn the_same_input_with_effects_is_identical_twice() {
    let mut document = document();
    let mut audio = AudioContent::new("tone.wav", 0);
    audio
        .effects
        .push(AudioEffect::new(AudioEffectKind::Compressor))
        .expect("compressor");
    audio
        .effects
        .push(reverb_with(0.3, 20.0, 0.4, 0.3))
        .expect("reverb");
    document
        .add_node(NodeContent::Audio(audio))
        .expect("audio node");
    document
        .add_master_audio_effect(AudioEffectKind::Eq)
        .expect("master eq");
    let mut store = AudioStore::default();
    tone(&mut store, "tone.wav");

    let first = mix_document(&document, &store, 0, 4_096, &HashSet::new());
    let second = mix_document(&document, &store, 0, 4_096, &HashSet::new());
    assert_eq!(first, second, "the effect mixer is deterministic");
    assert!(first.iter().any(|sample| *sample != 0.0));
}

#[test]
fn the_metered_mix_equals_the_plain_mix_over_the_same_range() {
    let mut document = document();
    let mut audio = AudioContent::new("tone.wav", 0);
    audio
        .effects
        .push(reverb_with(0.4, 30.0, 0.5, 0.5))
        .expect("reverb");
    document
        .add_node(NodeContent::Audio(audio))
        .expect("audio node");
    document
        .add_master_audio_effect(AudioEffectKind::Compressor)
        .expect("master compressor");
    let mut store = AudioStore::default();
    tone(&mut store, "tone.wav");

    let plain = mix_document(&document, &store, 1_024, 2_048, &HashSet::new());
    let mut meters = AudioMeters::default();
    let metered = mix_document_metered(
        &document,
        &store,
        1_024,
        2_048,
        &HashSet::new(),
        &mut meters,
    );
    assert_eq!(plain, metered, "meters never change the samples");
}

#[test]
fn meters_report_per_track_and_master_levels() {
    let mut document = document();
    let audio = AudioContent::new("tone.wav", 0);
    let node = document
        .add_node(NodeContent::Audio(audio))
        .expect("audio node");
    document
        .add_master_audio_effect(AudioEffectKind::Eq)
        .expect("master eq");
    let mut store = AudioStore::default();
    tone(&mut store, "tone.wav");

    let mut meters = AudioMeters::new(0);
    let mixed = mix_document_metered(&document, &store, 0, 1_024, &HashSet::new(), &mut meters);
    assert_eq!(meters.len(), document.len());
    let track = meters.track(node.raw() as usize).expect("the audio track");
    assert!(track.peak_left > 0.0);
    let peak_left = mixed
        .iter()
        .step_by(2)
        .fold(0.0_f32, |peak, sample| peak.max(sample.abs()));
    assert!((meters.master().peak_left - peak_left).abs() < 1e-6);
}
