//! The ordered per-track audio effect stack and the master bus (D-0068).
//!
//! Audio effects mirror the visual effect model (D-0032): an effect is a
//! parameter set, every parameter is a normal animatable channel addressed by
//! `<kind>.<param>` (`eq.low_gain`, `compressor.threshold`, `reverb.wet`), and
//! a stack holds at most one effect of each kind. The order of the vector is
//! the order of application.
//!
//! This module is pure data. It is independent of `motioner_io` (where the DSP
//! lives), of the renderer and of the UI, so the document and the DSL can
//! describe audio processing without linking a signal path.

use crate::animation::Animatable;
use crate::error::CoreError;

/// The kinds of audio effect a track can carry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum AudioEffectKind {
    /// Low shelf, peaking mid and high shelf biquads.
    Eq,
    /// Stereo-linked feed-forward compressor.
    Compressor,
    /// Deterministic algorithmic reverb.
    Reverb,
}

impl AudioEffectKind {
    /// Every kind, in display order.
    pub const ALL: [Self; 3] = [Self::Eq, Self::Compressor, Self::Reverb];

    /// Looks up a kind by its MDF name.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "eq" => Some(Self::Eq),
            "compressor" => Some(Self::Compressor),
            "reverb" => Some(Self::Reverb),
            _ => None,
        }
    }

    /// The MDF name of this kind.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Eq => "eq",
            Self::Compressor => "compressor",
            Self::Reverb => "reverb",
        }
    }

    /// The parameters this kind accepts, in display order.
    #[must_use]
    pub const fn params(self) -> &'static [AudioEffectParam] {
        match self {
            Self::Eq => &[
                AudioEffectParam::LowGain,
                AudioEffectParam::LowFreq,
                AudioEffectParam::MidGain,
                AudioEffectParam::MidFreq,
                AudioEffectParam::MidQ,
                AudioEffectParam::HighGain,
                AudioEffectParam::HighFreq,
            ],
            Self::Compressor => &[
                AudioEffectParam::Threshold,
                AudioEffectParam::Ratio,
                AudioEffectParam::Attack,
                AudioEffectParam::Release,
                AudioEffectParam::Makeup,
                AudioEffectParam::Knee,
            ],
            Self::Reverb => &[
                AudioEffectParam::RoomSize,
                AudioEffectParam::Damping,
                AudioEffectParam::Wet,
                AudioEffectParam::PreDelay,
            ],
        }
    }

    /// Whether the kind accepts `param`.
    #[must_use]
    pub fn accepts(self, param: AudioEffectParam) -> bool {
        self.params().contains(&param)
    }

    /// A human label for the inspector and errors.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Eq => "EQ",
            Self::Compressor => "Compressor",
            Self::Reverb => "Reverb",
        }
    }
}

/// One animatable parameter of an audio effect.
///
/// Every audio effect parameter is a scalar; unlike the visual `EffectParam`
/// there is no vector parameter and therefore no axis.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AudioEffectParam {
    /// Low-shelf gain in dB.
    LowGain,
    /// Low-shelf corner in Hz.
    LowFreq,
    /// Peaking-mid gain in dB.
    MidGain,
    /// Peaking-mid centre in Hz.
    MidFreq,
    /// Peaking-mid quality factor.
    MidQ,
    /// High-shelf gain in dB.
    HighGain,
    /// High-shelf corner in Hz.
    HighFreq,
    /// Compressor threshold in dB.
    Threshold,
    /// Compression ratio (`1` is off).
    Ratio,
    /// Attack time in ms.
    Attack,
    /// Release time in ms.
    Release,
    /// Make-up gain in dB.
    Makeup,
    /// Soft-knee width in dB.
    Knee,
    /// Reverb room size in `0.0..=1.0`.
    RoomSize,
    /// Reverb high-frequency damping in `0.0..=1.0`.
    Damping,
    /// Reverb wet mix in `0.0..=1.0`.
    Wet,
    /// Reverb pre-delay in ms.
    PreDelay,
}

impl AudioEffectParam {
    /// Every parameter, for error messages and round-trip tests.
    pub const ALL: [Self; 17] = [
        Self::LowGain,
        Self::LowFreq,
        Self::MidGain,
        Self::MidFreq,
        Self::MidQ,
        Self::HighGain,
        Self::HighFreq,
        Self::Threshold,
        Self::Ratio,
        Self::Attack,
        Self::Release,
        Self::Makeup,
        Self::Knee,
        Self::RoomSize,
        Self::Damping,
        Self::Wet,
        Self::PreDelay,
    ];

    /// The MDF name of the parameter.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::LowGain => "low_gain",
            Self::LowFreq => "low_freq",
            Self::MidGain => "mid_gain",
            Self::MidFreq => "mid_freq",
            Self::MidQ => "mid_q",
            Self::HighGain => "high_gain",
            Self::HighFreq => "high_freq",
            Self::Threshold => "threshold",
            Self::Ratio => "ratio",
            Self::Attack => "attack",
            Self::Release => "release",
            Self::Makeup => "makeup",
            Self::Knee => "knee",
            Self::RoomSize => "room_size",
            Self::Damping => "damping",
            Self::Wet => "wet",
            Self::PreDelay => "pre_delay",
        }
    }

    /// The parameter whose name is `name`, if any.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|param| param.name() == name)
    }

    /// The inclusive value range, for validation and the inspector.
    #[must_use]
    pub const fn range(self) -> (f64, f64) {
        match self {
            Self::LowGain | Self::MidGain | Self::HighGain | Self::Makeup => (-24.0, 24.0),
            Self::LowFreq => (20.0, 1_000.0),
            Self::MidFreq => (100.0, 12_000.0),
            Self::HighFreq => (1_000.0, 20_000.0),
            Self::MidQ => (0.1, 10.0),
            Self::Threshold => (-60.0, 0.0),
            Self::Ratio => (1.0, 20.0),
            Self::Attack => (0.1, 200.0),
            Self::Release => (10.0, 2_000.0),
            Self::Knee => (0.0, 24.0),
            Self::RoomSize | Self::Damping | Self::Wet => (0.0, 1.0),
            Self::PreDelay => (0.0, 250.0),
        }
    }

    /// The unit shown next to the value, or `""` for a bare ratio.
    #[must_use]
    pub const fn unit(self) -> &'static str {
        match self {
            Self::LowGain
            | Self::MidGain
            | Self::HighGain
            | Self::Makeup
            | Self::Threshold
            | Self::Knee => "dB",
            Self::LowFreq | Self::MidFreq | Self::HighFreq => "Hz",
            Self::Attack | Self::Release | Self::PreDelay => "ms",
            Self::Ratio | Self::MidQ | Self::RoomSize | Self::Damping | Self::Wet => "",
        }
    }
}

/// One fully-addressed animatable channel of an audio effect.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct AudioEffectChannel {
    /// The effect kind.
    pub kind: AudioEffectKind,
    /// The parameter.
    pub param: AudioEffectParam,
}

impl AudioEffectChannel {
    /// Builds a channel, rejecting a parameter the kind does not take.
    ///
    /// # Errors
    ///
    /// [`CoreError::InvalidContentValue`] when `kind` does not accept `param`.
    pub fn new(kind: AudioEffectKind, param: AudioEffectParam) -> Result<Self, CoreError> {
        if !kind.accepts(param) {
            return Err(CoreError::InvalidContentValue {
                field: format!("{}.{}", kind.name(), param.name()),
                reason: "not a parameter of this audio effect",
            });
        }
        Ok(Self { kind, param })
    }

    /// The override name: `<kind>.<param>`.
    #[must_use]
    pub fn name(self) -> String {
        format!("{}.{}", self.kind.name(), self.param.name())
    }

    /// Parses a full channel name, e.g. `compressor.threshold`.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        let (kind, param) = name.split_once('.')?;
        let kind = AudioEffectKind::from_name(kind)?;
        let param = AudioEffectParam::from_name(param)?;
        kind.accepts(param).then_some(Self { kind, param })
    }
}

/// The EQ parameters.
#[derive(Debug, Clone, PartialEq)]
pub struct EqEffect {
    /// Low-shelf gain in dB.
    pub low_gain: Animatable<f64>,
    /// Low-shelf corner in Hz.
    pub low_freq: Animatable<f64>,
    /// Peaking-mid gain in dB.
    pub mid_gain: Animatable<f64>,
    /// Peaking-mid centre in Hz.
    pub mid_freq: Animatable<f64>,
    /// Peaking-mid quality factor.
    pub mid_q: Animatable<f64>,
    /// High-shelf gain in dB.
    pub high_gain: Animatable<f64>,
    /// High-shelf corner in Hz.
    pub high_freq: Animatable<f64>,
}

/// The compressor parameters.
#[derive(Debug, Clone, PartialEq)]
pub struct CompressorEffect {
    /// Threshold in dB.
    pub threshold: Animatable<f64>,
    /// Compression ratio.
    pub ratio: Animatable<f64>,
    /// Attack time in ms.
    pub attack: Animatable<f64>,
    /// Release time in ms.
    pub release: Animatable<f64>,
    /// Make-up gain in dB.
    pub makeup: Animatable<f64>,
    /// Soft-knee width in dB.
    pub knee: Animatable<f64>,
}

/// The reverb parameters.
#[derive(Debug, Clone, PartialEq)]
pub struct ReverbEffect {
    /// Room size in `0.0..=1.0`.
    pub room_size: Animatable<f64>,
    /// High-frequency damping in `0.0..=1.0`.
    pub damping: Animatable<f64>,
    /// Wet mix in `0.0..=1.0`.
    pub wet: Animatable<f64>,
    /// Pre-delay in ms.
    pub pre_delay: Animatable<f64>,
}

/// One audio effect of a track's stack.
#[derive(Debug, Clone, PartialEq)]
pub enum AudioEffect {
    /// An EQ ([`AudioEffectKind::Eq`]).
    Eq(EqEffect),
    /// A compressor ([`AudioEffectKind::Compressor`]).
    Compressor(CompressorEffect),
    /// A reverb ([`AudioEffectKind::Reverb`]).
    Reverb(ReverbEffect),
}

impl AudioEffect {
    /// A new effect of `kind` with the authored defaults.
    #[must_use]
    pub fn new(kind: AudioEffectKind) -> Self {
        match kind {
            AudioEffectKind::Eq => Self::Eq(EqEffect {
                low_gain: Animatable::new(0.0),
                low_freq: Animatable::new(200.0),
                mid_gain: Animatable::new(0.0),
                mid_freq: Animatable::new(1_000.0),
                mid_q: Animatable::new(1.0),
                high_gain: Animatable::new(0.0),
                high_freq: Animatable::new(6_000.0),
            }),
            AudioEffectKind::Compressor => Self::Compressor(CompressorEffect {
                threshold: Animatable::new(-18.0),
                ratio: Animatable::new(4.0),
                attack: Animatable::new(10.0),
                release: Animatable::new(120.0),
                makeup: Animatable::new(0.0),
                knee: Animatable::new(6.0),
            }),
            AudioEffectKind::Reverb => Self::Reverb(ReverbEffect {
                room_size: Animatable::new(0.5),
                damping: Animatable::new(0.5),
                wet: Animatable::new(0.25),
                pre_delay: Animatable::new(20.0),
            }),
        }
    }

    /// The effect's kind.
    #[must_use]
    pub const fn kind(&self) -> AudioEffectKind {
        match self {
            Self::Eq(_) => AudioEffectKind::Eq,
            Self::Compressor(_) => AudioEffectKind::Compressor,
            Self::Reverb(_) => AudioEffectKind::Reverb,
        }
    }

    /// Whether this effect is of `kind`.
    #[must_use]
    pub fn is_kind(&self, kind: AudioEffectKind) -> bool {
        self.kind() == kind
    }

    /// Whether every parameter's static value is finite and inside its range.
    ///
    /// Keyframes can move a value outside the range, so this checks the base
    /// value the stack carries, not every sampled frame.
    #[must_use]
    pub fn is_valid(&self) -> bool {
        self.kind().params().iter().all(|param| {
            let Some(channel) = self.channel_ref(*param) else {
                return false;
            };
            let value = channel.value();
            let (low, high) = param.range();
            value.is_finite() && (low..=high).contains(&value)
        })
    }

    /// The channel of `param`, if this effect has it.
    #[must_use]
    pub fn channel_ref(&self, param: AudioEffectParam) -> Option<&Animatable<f64>> {
        match self {
            Self::Eq(effect) => match param {
                AudioEffectParam::LowGain => Some(&effect.low_gain),
                AudioEffectParam::LowFreq => Some(&effect.low_freq),
                AudioEffectParam::MidGain => Some(&effect.mid_gain),
                AudioEffectParam::MidFreq => Some(&effect.mid_freq),
                AudioEffectParam::MidQ => Some(&effect.mid_q),
                AudioEffectParam::HighGain => Some(&effect.high_gain),
                AudioEffectParam::HighFreq => Some(&effect.high_freq),
                _ => None,
            },
            Self::Compressor(effect) => match param {
                AudioEffectParam::Threshold => Some(&effect.threshold),
                AudioEffectParam::Ratio => Some(&effect.ratio),
                AudioEffectParam::Attack => Some(&effect.attack),
                AudioEffectParam::Release => Some(&effect.release),
                AudioEffectParam::Makeup => Some(&effect.makeup),
                AudioEffectParam::Knee => Some(&effect.knee),
                _ => None,
            },
            Self::Reverb(effect) => match param {
                AudioEffectParam::RoomSize => Some(&effect.room_size),
                AudioEffectParam::Damping => Some(&effect.damping),
                AudioEffectParam::Wet => Some(&effect.wet),
                AudioEffectParam::PreDelay => Some(&effect.pre_delay),
                _ => None,
            },
        }
    }

    /// The mutable channel of `param`, if this effect has it.
    #[must_use]
    pub fn channel_mut(&mut self, param: AudioEffectParam) -> Option<&mut Animatable<f64>> {
        match self {
            Self::Eq(effect) => match param {
                AudioEffectParam::LowGain => Some(&mut effect.low_gain),
                AudioEffectParam::LowFreq => Some(&mut effect.low_freq),
                AudioEffectParam::MidGain => Some(&mut effect.mid_gain),
                AudioEffectParam::MidFreq => Some(&mut effect.mid_freq),
                AudioEffectParam::MidQ => Some(&mut effect.mid_q),
                AudioEffectParam::HighGain => Some(&mut effect.high_gain),
                AudioEffectParam::HighFreq => Some(&mut effect.high_freq),
                _ => None,
            },
            Self::Compressor(effect) => match param {
                AudioEffectParam::Threshold => Some(&mut effect.threshold),
                AudioEffectParam::Ratio => Some(&mut effect.ratio),
                AudioEffectParam::Attack => Some(&mut effect.attack),
                AudioEffectParam::Release => Some(&mut effect.release),
                AudioEffectParam::Makeup => Some(&mut effect.makeup),
                AudioEffectParam::Knee => Some(&mut effect.knee),
                _ => None,
            },
            Self::Reverb(effect) => match param {
                AudioEffectParam::RoomSize => Some(&mut effect.room_size),
                AudioEffectParam::Damping => Some(&mut effect.damping),
                AudioEffectParam::Wet => Some(&mut effect.wet),
                AudioEffectParam::PreDelay => Some(&mut effect.pre_delay),
                _ => None,
            },
        }
    }
}

/// An ordered set of audio effects with at most one effect of each kind.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct AudioEffectStack {
    effects: Vec<AudioEffect>,
}

impl AudioEffectStack {
    /// An empty stack.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The effects, bottom to top.
    #[must_use]
    pub fn effects(&self) -> &[AudioEffect] {
        &self.effects
    }

    /// The mutable effects, bottom to top.
    #[must_use]
    pub fn effects_mut(&mut self) -> &mut Vec<AudioEffect> {
        &mut self.effects
    }

    /// Whether the stack is empty.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.effects.is_empty()
    }

    /// Number of effects.
    #[must_use]
    pub fn len(&self) -> usize {
        self.effects.len()
    }

    /// The effect of `kind`, if present.
    #[must_use]
    pub fn get(&self, kind: AudioEffectKind) -> Option<&AudioEffect> {
        self.effects.iter().find(|effect| effect.is_kind(kind))
    }

    /// The mutable effect of `kind`, if present.
    #[must_use]
    pub fn get_mut(&mut self, kind: AudioEffectKind) -> Option<&mut AudioEffect> {
        self.effects.iter_mut().find(|effect| effect.is_kind(kind))
    }

    /// Whether an effect of `kind` is present.
    #[must_use]
    pub fn contains(&self, kind: AudioEffectKind) -> bool {
        self.get(kind).is_some()
    }

    /// Adds `effect` at the top of the stack.
    ///
    /// # Errors
    ///
    /// [`CoreError::DuplicateEffect`] when the kind is already present.
    pub fn push(&mut self, effect: AudioEffect) -> Result<(), CoreError> {
        let kind = effect.kind();
        if self.contains(kind) {
            return Err(CoreError::DuplicateEffect { kind: kind.name() });
        }
        self.effects.push(effect);
        Ok(())
    }

    /// Removes and returns the effect of `kind`.
    ///
    /// # Errors
    ///
    /// [`CoreError::MissingEffect`] when the kind is absent.
    pub fn remove(&mut self, kind: AudioEffectKind) -> Result<AudioEffect, CoreError> {
        let Some(index) = self.effects.iter().position(|effect| effect.is_kind(kind)) else {
            return Err(CoreError::MissingEffect { kind: kind.name() });
        };
        Ok(self.effects.remove(index))
    }

    /// Moves the effect of `kind` to `index`.
    ///
    /// # Errors
    ///
    /// [`CoreError::MissingEffect`] when the kind is absent and
    /// [`CoreError::InvalidEffectOrder`] for an out-of-range index.
    pub fn move_to(&mut self, kind: AudioEffectKind, index: usize) -> Result<(), CoreError> {
        if index >= self.effects.len() {
            return Err(CoreError::InvalidEffectOrder {
                index,
                len: self.effects.len(),
            });
        }
        let Some(from) = self.effects.iter().position(|effect| effect.is_kind(kind)) else {
            return Err(CoreError::MissingEffect { kind: kind.name() });
        };
        let effect = self.effects.remove(from);
        self.effects.insert(index, effect);
        Ok(())
    }

    /// Replaces the stack with `kinds`, preserving the parameters of effects
    /// that stay.
    ///
    /// # Errors
    ///
    /// [`CoreError::DuplicateEffect`] when `kinds` repeats a kind.
    pub fn set_kinds(&mut self, kinds: &[AudioEffectKind]) -> Result<(), CoreError> {
        for (position, kind) in kinds.iter().enumerate() {
            if kinds[..position].contains(kind) {
                return Err(CoreError::DuplicateEffect { kind: kind.name() });
            }
        }
        let mut existing = std::mem::take(&mut self.effects);
        let mut next = Vec::with_capacity(kinds.len());
        for kind in kinds {
            let effect = existing
                .iter()
                .position(|effect| effect.is_kind(*kind))
                .map_or_else(|| AudioEffect::new(*kind), |index| existing.remove(index));
            next.push(effect);
        }
        self.effects = next;
        Ok(())
    }
}

/// The composition master bus: one audio effect stack applied after the sum.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct MasterBus {
    effects: AudioEffectStack,
}

impl MasterBus {
    /// An empty master bus (unity, no processing).
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The master effect stack.
    #[must_use]
    pub fn stack(&self) -> &AudioEffectStack {
        &self.effects
    }

    /// The mutable master effect stack.
    #[must_use]
    pub fn stack_mut(&mut self) -> &mut AudioEffectStack {
        &mut self.effects
    }

    /// The master effects, bottom to top.
    #[must_use]
    pub fn effects(&self) -> &[AudioEffect] {
        self.effects.effects()
    }

    /// Whether the master bus has no effects.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.effects.is_empty()
    }

    /// Number of master effects.
    #[must_use]
    pub fn len(&self) -> usize {
        self.effects.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kind_and_param_names_round_trip() {
        for kind in AudioEffectKind::ALL {
            assert_eq!(AudioEffectKind::from_name(kind.name()), Some(kind));
            assert_eq!(AudioEffect::new(kind).kind(), kind);
            for param in kind.params() {
                assert!(kind.accepts(*param));
                let channel = AudioEffectChannel::new(kind, *param).unwrap();
                assert_eq!(
                    AudioEffectChannel::from_name(&channel.name()),
                    Some(channel)
                );
                let (low, high) = param.range();
                assert!(low < high, "{}.{} range", kind.name(), param.name());
            }
        }
        assert_eq!(AudioEffectKind::from_name("limiter"), None);
    }

    #[test]
    fn channels_read_and_write_every_parameter() {
        for kind in AudioEffectKind::ALL {
            let mut effect = AudioEffect::new(kind);
            for param in kind.params() {
                let channel = AudioEffectChannel::new(kind, *param).unwrap();
                assert!(effect.channel_ref(*param).is_some(), "{}", channel.name());
                assert!(effect.channel_mut(*param).is_some(), "{}", channel.name());
            }
        }
    }

    #[test]
    fn a_stack_keeps_one_effect_of_each_kind() {
        let mut stack = AudioEffectStack::new();
        stack.push(AudioEffect::new(AudioEffectKind::Eq)).unwrap();
        assert!(stack.push(AudioEffect::new(AudioEffectKind::Eq)).is_err());
        stack
            .push(AudioEffect::new(AudioEffectKind::Reverb))
            .unwrap();
        assert_eq!(stack.len(), 2);
        stack
            .set_kinds(&[AudioEffectKind::Reverb, AudioEffectKind::Compressor])
            .unwrap();
        assert_eq!(
            stack
                .effects()
                .iter()
                .map(AudioEffect::kind)
                .collect::<Vec<_>>(),
            [AudioEffectKind::Reverb, AudioEffectKind::Compressor]
        );
        stack.remove(AudioEffectKind::Reverb).unwrap();
        assert_eq!(stack.len(), 1);
    }
}
