//! Audio effect channels, stack invariants and the master bus API (D-0068).

#![allow(clippy::float_cmp)]

use motioner_core::{
    AudioContent, AudioEffect, AudioEffectChannel, AudioEffectKind, AudioEffectParam, Color,
    Composition, CoreError, Document, Ease, FrameRate, NodeContent, Paint,
};

fn document() -> Document {
    let composition = Composition::new(
        "Audio",
        100,
        100,
        FrameRate::new(60, 1).expect("frame rate"),
        120,
        Color::BLACK,
    )
    .expect("composition");
    Document::new(composition)
}

#[test]
fn channel_names_round_trip_and_reject_foreign_parameters() {
    for kind in AudioEffectKind::ALL {
        for param in kind.params() {
            let channel = AudioEffectChannel::new(kind, *param).expect("accepted parameter");
            assert_eq!(
                AudioEffectChannel::from_name(&channel.name()),
                Some(channel),
                "{}",
                channel.name()
            );
            let (low, high) = param.range();
            assert!(low < high, "{} range", channel.name());
        }
    }
    assert_eq!(AudioEffectChannel::from_name("eq.threshold"), None);
    assert_eq!(AudioEffectChannel::from_name("compressor.mid_gain"), None);
    assert_eq!(AudioEffectChannel::from_name("reverb.blur"), None);
    assert_eq!(AudioEffectChannel::from_name("blur.radius"), None);
    assert!(AudioEffectChannel::new(AudioEffectKind::Eq, AudioEffectParam::Threshold).is_err());
}

#[test]
fn every_parameter_is_readable_and_writable() {
    for kind in AudioEffectKind::ALL {
        let mut effect = AudioEffect::new(kind);
        for param in kind.params() {
            assert!(effect.channel_ref(*param).is_some());
            assert!(effect.channel_mut(*param).is_some());
        }
    }
}

#[test]
fn stack_keeps_one_effect_of_each_kind_and_preserves_parameters() {
    let mut document = document();
    let node = document
        .add_node(NodeContent::Audio(AudioContent::new("tone.wav", 0)))
        .expect("audio node");
    document
        .add_audio_effect(node, AudioEffectKind::Eq)
        .expect("eq");
    let gain =
        AudioEffectChannel::new(AudioEffectKind::Eq, AudioEffectParam::LowGain).expect("channel");
    document.set_audio_effect(node, gain, 6.0).expect("write");
    assert!(document
        .add_audio_effect(node, AudioEffectKind::Eq)
        .is_err());

    document
        .add_audio_effect(node, AudioEffectKind::Reverb)
        .expect("reverb");
    document
        .set_audio_effect_stack(node, &[AudioEffectKind::Reverb, AudioEffectKind::Eq])
        .expect("reorder");
    let before = document.audio_effects(node).expect("stack").to_vec();
    assert!(document
        .set_audio_effect_stack(node, &[AudioEffectKind::Eq, AudioEffectKind::Eq])
        .is_err());
    assert_eq!(
        document.audio_effects(node).expect("stack"),
        before.as_slice(),
        "a rejected stack must not clear the existing effects"
    );
    let effects = document.audio_effects(node).expect("stack");
    assert_eq!(
        effects.iter().map(AudioEffect::kind).collect::<Vec<_>>(),
        [AudioEffectKind::Reverb, AudioEffectKind::Eq]
    );
    let eq = document
        .node(node)
        .and_then(|node| match node.content() {
            NodeContent::Audio(audio) => audio.effects.get(AudioEffectKind::Eq),
            _ => None,
        })
        .expect("eq survived the reorder");
    assert_eq!(
        eq.channel_ref(AudioEffectParam::LowGain)
            .expect("low gain")
            .value(),
        6.0,
        "reordering preserves parameters"
    );

    document
        .move_audio_effect(node, AudioEffectKind::Eq, 0)
        .expect("move");
    document
        .remove_audio_effect(node, AudioEffectKind::Reverb)
        .expect("remove");
    assert_eq!(
        document
            .audio_effects(node)
            .expect("stack")
            .iter()
            .map(AudioEffect::kind)
            .collect::<Vec<_>>(),
        [AudioEffectKind::Eq]
    );
}

#[test]
fn visual_nodes_reject_audio_effects() {
    let mut document = document();
    let node = document
        .add_node(NodeContent::rect(
            10.0,
            10.0,
            0.0,
            Paint {
                fill: Some(Color::WHITE),
                stroke: None,
            },
        ))
        .expect("rect");
    let error = document
        .add_audio_effect(node, AudioEffectKind::Eq)
        .expect_err("a rect has no audio");
    assert!(matches!(error, CoreError::InvalidContentValue { .. }));
    assert!(document.audio_effects(node).is_none());
}

#[test]
fn per_node_keyframes_are_recorded() {
    let mut document = document();
    let node = document
        .add_node(NodeContent::Audio(AudioContent::new("tone.wav", 0)))
        .expect("audio node");
    document
        .add_audio_effect(node, AudioEffectKind::Compressor)
        .expect("compressor");
    let channel = AudioEffectChannel::new(AudioEffectKind::Compressor, AudioEffectParam::Threshold)
        .expect("channel");
    document
        .add_audio_effect_keyframe(node, channel, 30, -12.0, Ease::Linear)
        .expect("keyframe");
    document
        .remove_audio_effect_keyframe(node, channel, 30)
        .expect("unkey");
    document
        .add_audio_effect_keyframe(node, channel, 30, -12.0, Ease::Linear)
        .expect("keyframe again");

    let effect = document
        .node(node)
        .and_then(|node| match node.content() {
            NodeContent::Audio(audio) => audio.effects.get(AudioEffectKind::Compressor),
            _ => None,
        })
        .expect("compressor");
    let keys = effect
        .channel_ref(AudioEffectParam::Threshold)
        .expect("threshold")
        .keys();
    assert_eq!(keys.len(), 1);
    assert_eq!(keys[0].value, -12.0);
    assert!(matches!(
        document.add_audio_effect_keyframe(
            node,
            channel,
            2_147_483_649, // one past the documented +/- 2^31 frame bound
            0.0,
            Ease::Linear
        ),
        Err(CoreError::FrameOutOfRange { .. })
    ));
}

#[test]
fn master_bus_has_the_same_stack_api() {
    let mut document = document();
    document
        .add_master_audio_effect(AudioEffectKind::Eq)
        .expect("master eq");
    assert!(document
        .add_master_audio_effect(AudioEffectKind::Eq)
        .is_err());
    document
        .add_master_audio_effect(AudioEffectKind::Compressor)
        .expect("master compressor");
    document
        .move_master_audio_effect(AudioEffectKind::Compressor, 0)
        .expect("move");
    assert_eq!(
        document
            .master_audio_effects()
            .iter()
            .map(AudioEffect::kind)
            .collect::<Vec<_>>(),
        [AudioEffectKind::Compressor, AudioEffectKind::Eq]
    );

    let channel =
        AudioEffectChannel::new(AudioEffectKind::Eq, AudioEffectParam::HighGain).expect("channel");
    document
        .set_master_audio_effect(channel, -6.0)
        .expect("write");
    document
        .add_master_audio_effect_keyframe(channel, 12, -3.0, Ease::Linear)
        .expect("keyframe");
    document
        .remove_master_audio_effect_keyframe(channel, 12)
        .expect("unkey");
    document
        .set_master_audio_effect_stack(&[AudioEffectKind::Reverb])
        .expect("stack");
    assert_eq!(
        document
            .master_audio_effects()
            .iter()
            .map(AudioEffect::kind)
            .collect::<Vec<_>>(),
        [AudioEffectKind::Reverb]
    );
    assert!(document
        .remove_master_audio_effect(AudioEffectKind::Eq)
        .is_err());
}

#[test]
fn out_of_range_values_are_rejected() {
    let mut document = document();
    let node = document
        .add_node(NodeContent::Audio(AudioContent::new("tone.wav", 0)))
        .expect("audio node");
    document
        .add_audio_effect(node, AudioEffectKind::Reverb)
        .expect("reverb");
    let channel =
        AudioEffectChannel::new(AudioEffectKind::Reverb, AudioEffectParam::Wet).expect("channel");
    assert!(document.set_audio_effect(node, channel, 1.5).is_err());
    assert!(document.set_audio_effect(node, channel, f64::NAN).is_err());
    assert!(document.set_audio_effect(node, channel, 1.0).is_ok());
}
