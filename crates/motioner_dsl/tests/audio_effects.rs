//! Audio effect DSL: `audio_effect`, `audio_effect_stack`, `key`, master
//! builtins and their errors (D-0068).

#![allow(clippy::float_cmp)]

use motioner_core::{AudioEffectKind, AudioEffectParam, NodeContent};
use motioner_dsl::{run, Limits};

const SOURCE: &str = r#"
comp("Audio", 1280, 720, 60, 2.0)
music = audio("tone.wav")
music.audio_effect("eq", low_gain=6, high_freq=8000)
music.key("eq.low_gain", 1.0, 3.0)
music.audio_effect("reverb", wet=0.3)
music.audio_effect_stack("eq,reverb")
master_effect("eq", low_gain=-3)
master_key("eq.low_gain", 1.0, 2.0)
master_effect("compressor", threshold=-12)
master_effect_stack("eq,compressor")
"#;

#[test]
fn audio_effects_and_master_builtins_round_trip() {
    let document = run(SOURCE, &Limits::default()).expect("audio effect program");
    let node = document
        .nodes()
        .find(|node| matches!(node.content(), NodeContent::Audio(_)))
        .expect("music node");
    let NodeContent::Audio(audio) = node.content() else {
        panic!("expected an audio node");
    };
    let kinds: Vec<AudioEffectKind> = audio
        .effects
        .effects()
        .iter()
        .map(motioner_core::AudioEffect::kind)
        .collect();
    assert_eq!(kinds, [AudioEffectKind::Eq, AudioEffectKind::Reverb]);
    let eq = audio.effects.get(AudioEffectKind::Eq).expect("eq");
    let low_gain = eq.channel_ref(AudioEffectParam::LowGain).expect("low gain");
    assert!((low_gain.value() - 6.0).abs() < 1e-9);
    assert_eq!(low_gain.keys().len(), 1, "the key was recorded on the eq");

    let master: Vec<AudioEffectKind> = document
        .master_audio_effects()
        .iter()
        .map(motioner_core::AudioEffect::kind)
        .collect();
    assert_eq!(master, [AudioEffectKind::Eq, AudioEffectKind::Compressor]);
    let master_eq = &document.master_audio_effects()[0];
    assert_eq!(
        master_eq
            .channel_ref(AudioEffectParam::LowGain)
            .expect("master low gain")
            .keys()
            .len(),
        1
    );
    let compressor = &document.master_audio_effects()[1];
    assert!(
        (compressor
            .channel_ref(AudioEffectParam::Threshold)
            .expect("threshold")
            .value()
            - -12.0)
            .abs()
            < 1e-9
    );
}

#[test]
fn an_audio_effect_rejects_a_parameter_of_another_kind() {
    let error = run(
        "comp(\"A\", 100, 100, 60, 1)\nmusic = audio(\"tone.wav\")\n\
         music.audio_effect(\"eq\", threshold=-10)",
        &Limits::default(),
    )
    .expect_err("eq has no threshold");
    assert!(error.to_string().contains("does not take"), "{error}");
}

#[test]
fn an_unknown_audio_kind_names_the_accepted_kinds() {
    let error = run(
        "comp(\"A\", 100, 100, 60, 1)\nmusic = audio(\"tone.wav\")\n\
         music.audio_effect(\"wobble\")",
        &Limits::default(),
    )
    .expect_err("unknown kind");
    let text = error.to_string();
    assert!(text.contains("eq") && text.contains("compressor") && text.contains("reverb"));
}

#[test]
fn an_out_of_range_audio_value_is_rejected() {
    let error = run(
        "comp(\"A\", 100, 100, 60, 1)\nmusic = audio(\"tone.wav\")\n\
         music.audio_effect(\"eq\", low_gain=99)",
        &Limits::default(),
    )
    .expect_err("low_gain is out of range");
    assert!(error.to_string().contains("range"), "{error}");
}

#[test]
fn audio_effects_need_an_audio_or_video_layer() {
    let error = run(
        "comp(\"A\", 100, 100, 60, 1)\ncard = rect(10, 10)\ncard.audio_effect(\"eq\")",
        &Limits::default(),
    )
    .expect_err("a rect has no audio");
    assert!(error.to_string().contains("audio"), "{error}");
}

#[test]
fn keying_an_audio_parameter_requires_the_effect() {
    let error = run(
        "comp(\"A\", 100, 100, 60, 1)\nmusic = audio(\"tone.wav\")\n\
         music.key(\"reverb.wet\", 1.0, 0.5)",
        &Limits::default(),
    )
    .expect_err("no reverb on the clip");
    assert!(error.to_string().contains("reverb"), "{error}");
}

#[test]
fn master_keying_requires_the_master_effect() {
    let error = run(
        "comp(\"A\", 100, 100, 60, 1)\nmaster_key(\"eq.low_gain\", 1.0, 2.0)",
        &Limits::default(),
    )
    .expect_err("no master eq");
    assert!(error.to_string().contains("master effect"), "{error}");
}

#[test]
fn visual_and_audio_channels_do_not_collide() {
    let document = run(
        "comp(\"A\", 100, 100, 60, 1)\nmusic = audio(\"tone.wav\")\n\
         music.audio_effect(\"eq\", mid_gain=3)\nmusic.key(\"eq.mid_gain\", 0.5, 6)\n\
         card = rect(10, 10)\ncard.effect(\"blur\", radius=4)\ncard.key(\"blur.radius\", 0.5, 9)",
        &Limits::default(),
    )
    .expect("both stacks coexist");
    let card = document
        .nodes()
        .find(|node| matches!(node.content(), NodeContent::Rect { .. }))
        .expect("rect");
    assert_eq!(card.effects().len(), 1);
    assert_eq!(card.effects()[0].kind(), motioner_core::EffectKind::Blur);
}
