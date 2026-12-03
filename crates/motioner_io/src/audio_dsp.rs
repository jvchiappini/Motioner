//! Deterministic audio DSP for the per-track effects and the master bus
//! (D-0068).
//!
//! Everything here is pure `f32` at 48 kHz, stereo interleaved, with no wall
//! clock and no random runtime state. The same input and sample range always
//! produce the same samples.
//!
//! # Automation
//!
//! Effect parameters are sampled from the document at the start of every
//! [`BLOCK_SIZE`]-sample block, not per sample. Coefficients, feedback and
//! wet mix are therefore piecewise constant over a block; filter and envelope
//! **state** carries across blocks. This keeps a keyable automation curve
//! smooth at audio rates without paying an animation sample per sample.
//!
//! # Allocation
//!
//! [`EffectChainState`] owns every delay line and filter state. Callers create
//! one state per mix call and reuse it for every clip and for the master bus.
//! Processing allocates nothing; the only heap use is the state itself and the
//! mix scratch buffer, both allocated once per call.
//!
//! # State and reset
//!
//! [`process_chain`] resets its state before running. Preview ranges and
//! scrub grains therefore start with fresh filter, compressor and reverb
//! state; the export path processes the composition from sample zero, where a
//! fresh state is the authored state. Reverb tails from audio before a
//! preview range are not reconstructed, which is the documented preview
//! limitation.
//!
//! # Denormals
//!
//! Every filter, comb and all-pass stage flushes magnitudes below
//! [`DENORMAL_FLOOR`] to zero. A decaying reverb tail therefore settles to
//! exact silence instead of entering the denormal range.

#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    clippy::many_single_char_names,
    clippy::module_name_repetitions,
    clippy::similar_names,
    clippy::too_many_lines
)]

use motioner_core::{Animatable, AudioEffect};

use crate::audio::SAMPLE_RATE;

/// Audio samples per automation block.
pub const BLOCK_SIZE: usize = 64;

/// Magnitudes below this are flushed to zero.
pub const DENORMAL_FLOOR: f32 = 1.0e-20;

const SAMPLE_RATE_HZ: f64 = SAMPLE_RATE as f64;
const PI: f64 = std::f64::consts::PI;

/// Freeverb comb tunings, applied at 48 kHz as fixed tables.
const COMB_DELAYS: [usize; 8] = [1116, 1188, 1277, 1356, 1422, 1491, 1557, 1617];
/// Freeverb all-pass tunings.
const ALLPASS_DELAYS: [usize; 4] = [556, 441, 341, 225];
/// Right-channel delay offset (Freeverb's stereo spread).
const STEREO_SPREAD: usize = 23;
const MAX_COMB: usize = 1617 + STEREO_SPREAD;
const MAX_ALLPASS: usize = 556 + STEREO_SPREAD;
/// One sample of slack so a 250 ms pre-delay still reads real history.
const MAX_PRE_DELAY: usize = 12_001;

const REVERB_INPUT_GAIN: f32 = 0.015;
const REVERB_OUTPUT_GAIN: f32 = 0.25;
const REVERB_FEEDBACK_BASE: f32 = 0.7;
const REVERB_FEEDBACK_SCALE: f32 = 0.28;
const ALLPASS_FEEDBACK: f32 = 0.5;

/// Flushes one sample's denormal tail to zero, and never lets NaN or infinity
/// escape the signal path.
#[inline]
fn flush_sample(value: f32) -> f32 {
    if !value.is_finite() || value.abs() < DENORMAL_FLOOR {
        0.0
    } else {
        value
    }
}

/// Per-track output levels, written while mixing.
///
/// All values are linear (`0.0..=1.0` at full scale). Reading a snapshot never
/// allocates; only [`AudioMeters::prepare`] resizes the track vector.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct TrackMeters {
    /// Largest absolute left sample.
    pub peak_left: f32,
    /// Largest absolute right sample.
    pub peak_right: f32,
    /// Root-mean-square left level.
    pub rms_left: f32,
    /// Root-mean-square right level.
    pub rms_right: f32,
}

/// Meter snapshots for every track and the master bus.
///
/// Track `i` is the `i`th node in [`motioner_core::Document::nodes`] order, so
/// the editor can line meters up with its layer list. Non-audio nodes stay at
/// zero.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct AudioMeters {
    tracks: Vec<TrackMeters>,
    master: TrackMeters,
}

impl AudioMeters {
    /// A snapshot sized for `track_count` tracks.
    #[must_use]
    pub fn new(track_count: usize) -> Self {
        let mut meters = Self::default();
        meters.prepare(track_count);
        meters
    }

    /// One meter per track.
    #[must_use]
    pub fn tracks(&self) -> &[TrackMeters] {
        &self.tracks
    }

    /// The meter of track `index`, if it exists.
    #[must_use]
    pub fn track(&self, index: usize) -> Option<&TrackMeters> {
        self.tracks.get(index)
    }

    /// The master meter.
    #[must_use]
    pub fn master(&self) -> &TrackMeters {
        &self.master
    }

    /// Number of tracks.
    #[must_use]
    pub fn len(&self) -> usize {
        self.tracks.len()
    }

    /// Whether the snapshot has no tracks.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.tracks.is_empty()
    }

    pub(crate) fn prepare(&mut self, track_count: usize) {
        self.tracks.resize(track_count, TrackMeters::default());
        for track in &mut self.tracks {
            *track = TrackMeters::default();
        }
        self.master = TrackMeters::default();
    }

    pub(crate) fn write_track(&mut self, index: usize, samples: &[f32]) {
        if let Some(track) = self.tracks.get_mut(index) {
            *track = measure(samples);
        }
    }

    pub(crate) fn write_master(&mut self, samples: &[f32]) {
        self.master = measure(samples);
    }
}

/// Peak and RMS of one interleaved stereo buffer.
fn measure(samples: &[f32]) -> TrackMeters {
    let mut meters = TrackMeters::default();
    let mut sum_left = 0.0_f64;
    let mut sum_right = 0.0_f64;
    let mut frames = 0_u64;
    for frame in samples.chunks_exact(2) {
        let left = frame[0];
        let right = frame[1];
        meters.peak_left = meters.peak_left.max(left.abs());
        meters.peak_right = meters.peak_right.max(right.abs());
        sum_left += f64::from(left) * f64::from(left);
        sum_right += f64::from(right) * f64::from(right);
        frames += 1;
    }
    if frames > 0 {
        let scale = 1.0 / frames as f64;
        meters.rms_left = (sum_left * scale).sqrt() as f32;
        meters.rms_right = (sum_right * scale).sqrt() as f32;
    }
    meters
}

#[derive(Clone, Copy, Default)]
struct Coefficients {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
}

fn normalized(b0: f64, b1: f64, b2: f64, a0: f64, a1: f64, a2: f64) -> Coefficients {
    let inv = 1.0 / a0;
    Coefficients {
        b0: (b0 * inv) as f32,
        b1: (b1 * inv) as f32,
        b2: (b2 * inv) as f32,
        a1: (a1 * inv) as f32,
        a2: (a2 * inv) as f32,
    }
}

/// The exact pass-through biquad, so a 0 dB band cannot add rounding noise.
fn identity() -> Coefficients {
    Coefficients {
        b0: 1.0,
        b1: 0.0,
        b2: 0.0,
        a1: 0.0,
        a2: 0.0,
    }
}

fn shelf_alpha(w0: f64) -> f64 {
    w0.sin() / 2.0 * std::f64::consts::SQRT_2
}

fn low_shelf(gain_db: f64, freq: f64) -> Coefficients {
    if gain_db == 0.0 {
        return identity();
    }
    let a = 10.0_f64.powf(gain_db / 40.0);
    let w0 = 2.0 * PI * freq.clamp(20.0, 20_000.0) / SAMPLE_RATE_HZ;
    let cos = w0.cos();
    let alpha = shelf_alpha(w0);
    let sqrt_a = a.sqrt();
    let b0 = a * ((a + 1.0) - (a - 1.0) * cos + 2.0 * sqrt_a * alpha);
    let b1 = 2.0 * a * ((a - 1.0) - (a + 1.0) * cos);
    let b2 = a * ((a + 1.0) - (a - 1.0) * cos - 2.0 * sqrt_a * alpha);
    let a0 = (a + 1.0) + (a - 1.0) * cos + 2.0 * sqrt_a * alpha;
    let a1 = -2.0 * ((a - 1.0) + (a + 1.0) * cos);
    let a2 = (a + 1.0) + (a - 1.0) * cos - 2.0 * sqrt_a * alpha;
    normalized(b0, b1, b2, a0, a1, a2)
}

fn high_shelf(gain_db: f64, freq: f64) -> Coefficients {
    if gain_db == 0.0 {
        return identity();
    }
    let a = 10.0_f64.powf(gain_db / 40.0);
    let w0 = 2.0 * PI * freq.clamp(20.0, 20_000.0) / SAMPLE_RATE_HZ;
    let cos = w0.cos();
    let alpha = shelf_alpha(w0);
    let sqrt_a = a.sqrt();
    let b0 = a * ((a + 1.0) + (a - 1.0) * cos + 2.0 * sqrt_a * alpha);
    let b1 = -2.0 * a * ((a - 1.0) + (a + 1.0) * cos);
    let b2 = a * ((a + 1.0) + (a - 1.0) * cos - 2.0 * sqrt_a * alpha);
    let a0 = (a + 1.0) - (a - 1.0) * cos + 2.0 * sqrt_a * alpha;
    let a1 = 2.0 * ((a - 1.0) - (a + 1.0) * cos);
    let a2 = (a + 1.0) - (a - 1.0) * cos - 2.0 * sqrt_a * alpha;
    normalized(b0, b1, b2, a0, a1, a2)
}

fn peaking(gain_db: f64, freq: f64, q: f64) -> Coefficients {
    if gain_db == 0.0 {
        return identity();
    }
    let a = 10.0_f64.powf(gain_db / 40.0);
    let w0 = 2.0 * PI * freq.clamp(20.0, 20_000.0) / SAMPLE_RATE_HZ;
    let cos = w0.cos();
    let alpha = w0.sin() / (2.0 * q.max(0.1));
    let b0 = 1.0 + alpha * a;
    let b1 = -2.0 * cos;
    let b2 = 1.0 - alpha * a;
    let a0 = 1.0 + alpha / a;
    let a1 = -2.0 * cos;
    let a2 = 1.0 - alpha / a;
    normalized(b0, b1, b2, a0, a1, a2)
}

#[derive(Clone, Copy, Default)]
struct Biquad {
    coeffs: Coefficients,
    x1: f32,
    x2: f32,
    y1: f32,
    y2: f32,
}

impl Biquad {
    fn set(&mut self, coeffs: Coefficients) {
        self.coeffs = coeffs;
    }

    fn process(&mut self, x: f32) -> f32 {
        let c = self.coeffs;
        let y = c.b0 * x + c.b1 * self.x1 + c.b2 * self.x2 - c.a1 * self.y1 - c.a2 * self.y2;
        self.x2 = self.x1;
        self.x1 = x;
        self.y2 = self.y1;
        self.y1 = y;
        flush_sample(y)
    }
}

#[derive(Clone, Copy)]
struct EqParams {
    low_gain: f64,
    low_freq: f64,
    mid_gain: f64,
    mid_freq: f64,
    mid_q: f64,
    high_gain: f64,
    high_freq: f64,
}

fn sample_param(value: &Animatable<f64>, frame: f64, range: (f64, f64)) -> f64 {
    let sampled = motioner_eval::sample_at(value, frame);
    if sampled.is_finite() {
        sampled.clamp(range.0, range.1)
    } else {
        0.0_f64.clamp(range.0, range.1)
    }
}

impl EqParams {
    fn sample(effect: &motioner_core::EqEffect, frame: f64) -> Self {
        Self {
            low_gain: sample_param(&effect.low_gain, frame, (-24.0, 24.0)),
            low_freq: sample_param(&effect.low_freq, frame, (20.0, 1_000.0)),
            mid_gain: sample_param(&effect.mid_gain, frame, (-24.0, 24.0)),
            mid_freq: sample_param(&effect.mid_freq, frame, (100.0, 12_000.0)),
            mid_q: sample_param(&effect.mid_q, frame, (0.1, 10.0)),
            high_gain: sample_param(&effect.high_gain, frame, (-24.0, 24.0)),
            high_freq: sample_param(&effect.high_freq, frame, (1_000.0, 20_000.0)),
        }
    }
}

#[derive(Clone, Copy, Default)]
struct EqState {
    low: [Biquad; 2],
    mid: [Biquad; 2],
    high: [Biquad; 2],
}

impl EqState {
    fn process(&mut self, buffer: &mut [f32], params: &EqParams) {
        let low = low_shelf(params.low_gain, params.low_freq);
        let mid = peaking(params.mid_gain, params.mid_freq, params.mid_q);
        let high = high_shelf(params.high_gain, params.high_freq);
        for channel in 0..2 {
            self.low[channel].set(low);
            self.mid[channel].set(mid);
            self.high[channel].set(high);
        }
        for frame in buffer.chunks_exact_mut(2) {
            for (channel, sample) in frame.iter_mut().enumerate() {
                let y = self.low[channel].process(*sample);
                let y = self.mid[channel].process(y);
                *sample = self.high[channel].process(y);
            }
        }
    }
}

#[derive(Clone, Copy)]
struct CompressorParams {
    threshold: f32,
    ratio: f32,
    attack: f32,
    release: f32,
    makeup: f32,
    knee: f32,
}

impl CompressorParams {
    fn sample(effect: &motioner_core::CompressorEffect, frame: f64) -> Self {
        Self {
            threshold: sample_param(&effect.threshold, frame, (-60.0, 0.0)) as f32,
            ratio: sample_param(&effect.ratio, frame, (1.0, 20.0)) as f32,
            attack: sample_param(&effect.attack, frame, (0.1, 200.0)) as f32,
            release: sample_param(&effect.release, frame, (10.0, 2_000.0)) as f32,
            makeup: sample_param(&effect.makeup, frame, (-24.0, 24.0)) as f32,
            knee: sample_param(&effect.knee, frame, (0.0, 24.0)) as f32,
        }
    }
}

#[derive(Clone, Copy, Default)]
struct CompressorState {
    gain_db: f32,
}

fn time_coefficient(milliseconds: f32) -> f32 {
    let seconds = f64::from(milliseconds.max(0.1) / 1_000.0);
    (-1.0 / (seconds * SAMPLE_RATE_HZ)).exp() as f32
}

fn gain_reduction(level_db: f32, threshold: f32, ratio: f32, knee: f32) -> f32 {
    let slope = 1.0 - 1.0 / ratio.max(1.0);
    if knee <= 0.0 {
        return if level_db > threshold {
            (level_db - threshold) * slope
        } else {
            0.0
        };
    }
    let half = knee * 0.5;
    if level_db <= threshold - half {
        0.0
    } else if level_db >= threshold + half {
        (level_db - threshold) * slope
    } else {
        let x = level_db - (threshold - half);
        slope * x * x / (2.0 * knee)
    }
}

impl CompressorState {
    fn process(&mut self, buffer: &mut [f32], params: &CompressorParams) {
        let attack = time_coefficient(params.attack);
        let release = time_coefficient(params.release);
        for frame in buffer.chunks_exact_mut(2) {
            let detector = frame[0].abs().max(frame[1].abs());
            let level_db = 20.0 * (detector + 1.0e-9).log10();
            let target = gain_reduction(level_db, params.threshold, params.ratio, params.knee);
            let coefficient = if target > self.gain_db {
                attack
            } else {
                release
            };
            self.gain_db = coefficient * self.gain_db + (1.0 - coefficient) * target;
            let gain = 10.0_f32.powf((params.makeup - self.gain_db) / 20.0);
            frame[0] = flush_sample(frame[0] * gain);
            frame[1] = flush_sample(frame[1] * gain);
        }
    }
}

#[derive(Clone)]
struct Comb {
    buffer: [f32; MAX_COMB],
    length: usize,
    index: usize,
    filter: f32,
}

impl Comb {
    fn new(length: usize) -> Self {
        Self {
            buffer: [0.0; MAX_COMB],
            length: length.min(MAX_COMB),
            index: 0,
            filter: 0.0,
        }
    }

    fn reset(&mut self) {
        self.buffer = [0.0; MAX_COMB];
        self.index = 0;
        self.filter = 0.0;
    }

    fn process(&mut self, input: f32, feedback: f32, damping: f32) -> f32 {
        let output = self.buffer[self.index];
        self.filter = flush_sample(output * (1.0 - damping) + self.filter * damping);
        self.buffer[self.index] = flush_sample(input + self.filter * feedback);
        self.index += 1;
        if self.index >= self.length {
            self.index = 0;
        }
        flush_sample(output)
    }
}

#[derive(Clone)]
struct Allpass {
    buffer: [f32; MAX_ALLPASS],
    length: usize,
    index: usize,
}

impl Allpass {
    fn new(length: usize) -> Self {
        Self {
            buffer: [0.0; MAX_ALLPASS],
            length: length.min(MAX_ALLPASS),
            index: 0,
        }
    }

    fn reset(&mut self) {
        self.buffer = [0.0; MAX_ALLPASS];
        self.index = 0;
    }

    fn process(&mut self, input: f32) -> f32 {
        let buffered = self.buffer[self.index];
        let output = -input + buffered;
        self.buffer[self.index] = flush_sample(input + buffered * ALLPASS_FEEDBACK);
        self.index += 1;
        if self.index >= self.length {
            self.index = 0;
        }
        flush_sample(output)
    }
}

struct ReverbState {
    combs: [[Comb; 8]; 2],
    allpasses: [[Allpass; 4]; 2],
    pre_delay: [[f32; MAX_PRE_DELAY]; 2],
    pre_index: usize,
}

#[allow(clippy::large_stack_arrays)] // the state is boxed once per mix call
impl ReverbState {
    fn new() -> Self {
        Self {
            combs: [
                std::array::from_fn(|i| Comb::new(COMB_DELAYS[i])),
                std::array::from_fn(|i| Comb::new(COMB_DELAYS[i] + STEREO_SPREAD)),
            ],
            allpasses: [
                std::array::from_fn(|i| Allpass::new(ALLPASS_DELAYS[i])),
                std::array::from_fn(|i| Allpass::new(ALLPASS_DELAYS[i] + STEREO_SPREAD)),
            ],
            pre_delay: [[0.0; MAX_PRE_DELAY]; 2],
            pre_index: 0,
        }
    }

    fn reset(&mut self) {
        for channel in 0..2 {
            for comb in &mut self.combs[channel] {
                comb.reset();
            }
            for allpass in &mut self.allpasses[channel] {
                allpass.reset();
            }
            self.pre_delay[channel] = [0.0; MAX_PRE_DELAY];
        }
        self.pre_index = 0;
    }

    fn process(&mut self, buffer: &mut [f32], params: &ReverbParams) {
        let feedback =
            (params.room_size * REVERB_FEEDBACK_SCALE + REVERB_FEEDBACK_BASE).clamp(0.0, 0.98);
        let damping = params.damping.clamp(0.0, 1.0);
        let wet = params.wet.clamp(0.0, 1.0);
        let delay = ((f64::from(params.pre_delay) / 1_000.0 * SAMPLE_RATE_HZ).round() as usize)
            .min(MAX_PRE_DELAY - 1);
        for frame in buffer.chunks_exact_mut(2) {
            let dry_left = frame[0];
            let dry_right = frame[1];
            self.pre_delay[0][self.pre_index] = dry_left;
            self.pre_delay[1][self.pre_index] = dry_right;
            let read = (self.pre_index + MAX_PRE_DELAY - delay) % MAX_PRE_DELAY;
            let input_left = self.pre_delay[0][read] * REVERB_INPUT_GAIN;
            let input_right = self.pre_delay[1][read] * REVERB_INPUT_GAIN;

            let mut wet_left = 0.0;
            for comb in &mut self.combs[0] {
                wet_left += comb.process(input_left, feedback, damping);
            }
            let mut wet_right = 0.0;
            for comb in &mut self.combs[1] {
                wet_right += comb.process(input_right, feedback, damping);
            }
            for allpass in &mut self.allpasses[0] {
                wet_left = allpass.process(wet_left);
            }
            for allpass in &mut self.allpasses[1] {
                wet_right = allpass.process(wet_right);
            }

            self.pre_index += 1;
            if self.pre_index >= MAX_PRE_DELAY {
                self.pre_index = 0;
            }

            let dry_mix = 1.0 - wet;
            frame[0] = flush_sample(dry_left * dry_mix + wet_left * REVERB_OUTPUT_GAIN * wet);
            frame[1] = flush_sample(dry_right * dry_mix + wet_right * REVERB_OUTPUT_GAIN * wet);
        }
    }
}

#[derive(Clone, Copy)]
struct ReverbParams {
    room_size: f32,
    damping: f32,
    wet: f32,
    pre_delay: f32,
}

impl ReverbParams {
    fn sample(effect: &motioner_core::ReverbEffect, frame: f64) -> Self {
        Self {
            room_size: sample_param(&effect.room_size, frame, (0.0, 1.0)) as f32,
            damping: sample_param(&effect.damping, frame, (0.0, 1.0)) as f32,
            wet: sample_param(&effect.wet, frame, (0.0, 1.0)) as f32,
            pre_delay: sample_param(&effect.pre_delay, frame, (0.0, 250.0)) as f32,
        }
    }
}

/// The reusable DSP state of one effect chain.
///
/// Create one per mix call and pass it to [`process_chain`] for every clip and
/// once for the master bus; the call resets it first.
pub struct EffectChainState {
    eq: EqState,
    compressor: CompressorState,
    reverb: ReverbState,
}

impl EffectChainState {
    /// Allocates the delay lines and zeroes every filter.
    #[must_use]
    pub fn new() -> Self {
        Self {
            eq: EqState::default(),
            compressor: CompressorState::default(),
            reverb: ReverbState::new(),
        }
    }

    /// Zeroes filter, envelope and reverb state.
    pub fn reset(&mut self) {
        self.eq = EqState::default();
        self.compressor = CompressorState::default();
        self.reverb.reset();
    }
}

impl Default for EffectChainState {
    fn default() -> Self {
        Self::new()
    }
}

/// Applies `effects` in order to `buffer` (interleaved stereo `f32`).
///
/// `start_sample` is the absolute output sample of `buffer[0]` and `rate` is
/// the composition frame rate; together they drive block automation. The
/// state is reset before processing, so every call is deterministic.
pub fn process_chain(
    effects: &[AudioEffect],
    rate: f64,
    start_sample: u64,
    state: &mut EffectChainState,
    buffer: &mut [f32],
) {
    state.reset();
    if effects.is_empty() || buffer.len() < 2 {
        return;
    }
    let frames = buffer.len() / 2;
    let mut offset = 0;
    while offset < frames {
        let block = (frames - offset).min(BLOCK_SIZE);
        let block_start = start_sample + offset as u64;
        let frame = block_start as f64 / SAMPLE_RATE_HZ * rate;
        let end = (offset + block) * 2;
        let slice = &mut buffer[offset * 2..end];
        for effect in effects {
            match effect {
                AudioEffect::Eq(eq) => {
                    let params = EqParams::sample(eq, frame);
                    state.eq.process(slice, &params);
                }
                AudioEffect::Compressor(compressor) => {
                    let params = CompressorParams::sample(compressor, frame);
                    state.compressor.process(slice, &params);
                }
                AudioEffect::Reverb(reverb) => {
                    let params = ReverbParams::sample(reverb, frame);
                    state.reverb.process(slice, &params);
                }
            }
        }
        offset += block;
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::float_cmp)]

    use super::*;

    #[test]
    fn flat_eq_is_the_identity() {
        let mut state = EqState::default();
        let params = EqParams {
            low_gain: 0.0,
            low_freq: 200.0,
            mid_gain: 0.0,
            mid_freq: 1_000.0,
            mid_q: 1.0,
            high_gain: 0.0,
            high_freq: 6_000.0,
        };
        let mut buffer = [0.0_f32; 8];
        buffer[0] = 1.0;
        buffer[1] = -0.5;
        let expected = buffer;
        state.process(&mut buffer, &params);
        assert_eq!(buffer, expected, "0 dB on every band is a pass-through");
    }

    #[test]
    fn compressor_curve_matches_the_piecewise_definition() {
        let slope = 1.0 - 1.0 / 4.0;
        assert_eq!(gain_reduction(-30.0, -20.0, 4.0, 0.0), 0.0);
        assert!((gain_reduction(-10.0, -20.0, 4.0, 0.0) - 10.0 * slope).abs() < 1e-4);
        // Inside a 6 dB knee centred on -20: half-way in, a quarter of the slope.
        let inside = gain_reduction(-20.0, -20.0, 4.0, 6.0);
        assert!((inside - slope * 9.0 / 12.0).abs() < 1e-4);
    }

    #[test]
    fn the_denormal_floor_settles_to_exact_zero() {
        assert_eq!(flush_sample(1.0e-30), 0.0);
        assert_eq!(flush_sample(-1.0e-30), 0.0);
        assert_eq!(flush_sample(0.25), 0.25);
        assert_eq!(flush_sample(f32::NAN), 0.0);
        assert_eq!(flush_sample(f32::INFINITY), 0.0);
    }

    #[test]
    fn reverb_delay_tables_are_fixed_and_bounded() {
        assert_eq!(COMB_DELAYS.len(), 8);
        assert_eq!(ALLPASS_DELAYS.len(), 4);
        for length in COMB_DELAYS {
            assert!(length > 0 && length < MAX_COMB);
        }
        for length in ALLPASS_DELAYS {
            assert!(length > 0 && length < MAX_ALLPASS);
        }
    }

    #[test]
    fn a_dry_reverb_chain_is_bit_exact() {
        let AudioEffect::Reverb(mut reverb) =
            AudioEffect::new(motioner_core::AudioEffectKind::Reverb)
        else {
            unreachable!("the reverb kind builds a reverb");
        };
        reverb.wet = Animatable::new(0.0);
        let effects = [AudioEffect::Reverb(reverb)];
        let mut state = EffectChainState::new();
        let mut buffer = [0.0_f32; 32];
        for (index, sample) in buffer.iter_mut().enumerate() {
            *sample = if index % 2 == 0 { 0.125 } else { -0.25 };
        }
        let expected = buffer;
        process_chain(&effects, 60.0, 0, &mut state, &mut buffer);
        assert_eq!(buffer, expected, "wet=0 must not change the dry path");
    }
}
