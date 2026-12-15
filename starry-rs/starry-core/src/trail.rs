//! CPU-side history for the decaying layers (flasher, satellites, shooting
//! stars).
//!
//! These layers used to live in full-screen ping-pong textures: each frame
//! a fullscreen pass faded the previous texture, a second pass drew the new
//! sprites on top, and the composite sampled the result. On a 6K display
//! each of those passes reads and writes ~80 MB on a tile-based GPU, even
//! for the flasher, which is a single small disc. Together the three
//! layers cost ~5 ms of GPU time per frame for a few hundred lit pixels.
//!
//! Fading is (nearly) linear, so the texture was just the sum of every
//! sprite emitted so far, each scaled by its own fade. `Trail` keeps that
//! list on the CPU and the surviving sprites are drawn straight into the
//! final pass. A busy sky holds a few thousand tiny sprites, far cheaper
//! than one fullscreen pass.
//!
//! The old shader did `pixel = max(pixel * keep - eps, 0)` per frame. The
//! `eps` is what makes a trail end cleanly instead of leaving faint ghost
//! lines, but it acts per *pixel*, and a trail pixel is covered by dozens of
//! overlapping sprites (18 per shooting star per frame), so subtracting it
//! per sprite would cut tails far too short. Instead every sprite carries a
//! fade `f` that follows the old curve for a full-brightness pixel,
//! `f = max(f * keep - eps, 0)` from 1, and is drawn at `color * f`. A
//! bright trail pixel then fades exactly as before and every sprite of an
//! emission is gone at the same age a full-brightness pixel used to clear.

use crate::sprite::SpriteInstance;

/// Linear-space amount the old `decay.wgsl` subtracted per frame.
const DECAY_EPS: f32 = 1.0 / 2048.0;

/// How a layer's new sprites combine with what is already there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrailMode {
    /// New sprites are added on top of the fading history (satellites,
    /// shooting stars: additive layers).
    Accumulate,
    /// New sprites replace the history (the flasher: every ON frame redraws
    /// the same disc at full intensity, `Over` the faded copy).
    Replace,
}

pub struct Trail {
    mode: TrailMode,
    /// Sprites as emitted (full-strength color).
    base: Vec<SpriteInstance>,
    /// Current fade of each sprite in `base`, in (0, 1].
    fade: Vec<f32>,
    /// `base[i]` with color scaled by `fade[i]`: what gets drawn.
    out: Vec<SpriteInstance>,
}

impl Trail {
    pub fn new(mode: TrailMode) -> Self {
        Self {
            mode,
            base: Vec::new(),
            fade: Vec::new(),
            out: Vec::new(),
        }
    }

    /// Fade the existing sprites by `keep`, then add this frame's sprites
    /// at full strength. Returns everything that should be drawn this frame.
    pub fn advance(&mut self, keep: f32, new: &[SpriteInstance]) -> &[SpriteInstance] {
        if keep <= 0.0 || (self.mode == TrailMode::Replace && !new.is_empty()) {
            self.base.clear();
            self.fade.clear();
        } else {
            // Even at keep = 1 (frozen time) eps still applies, as it did in
            // the shader, so the list can't grow without bound.
            let mut i = 0;
            while i < self.fade.len() {
                let f = self.fade[i] * keep - DECAY_EPS;
                if f > 0.0 {
                    self.fade[i] = f;
                    i += 1;
                } else {
                    self.fade.swap_remove(i);
                    self.base.swap_remove(i);
                }
            }
        }
        self.base.extend_from_slice(new);
        self.fade.resize(self.base.len(), 1.0);

        self.out.clear();
        self.out.extend(
            self.base
                .iter()
                .zip(&self.fade)
                .map(|(s, &f)| SpriteInstance::new(s.position, s.size, s.color.map(|c| c * f))),
        );
        &self.out
    }

    pub fn sprites(&self) -> &[SpriteInstance] {
        &self.out
    }

    pub fn clear(&mut self) {
        self.base.clear();
        self.fade.clear();
        self.out.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sprite(v: f32) -> SpriteInstance {
        SpriteInstance::new([0.0, 0.0], 1.0, [v, v, v, v])
    }

    #[test]
    fn follows_the_old_shader_curve_and_drops_finished_sprites() {
        let mut t = Trail::new(TrailMode::Accumulate);
        t.advance(0.5, &[sprite(1.0), sprite(0.1)]);
        let s = t.advance(0.5, &[]);
        let f = 0.5 - DECAY_EPS;
        assert!((s[0].color[0] - f).abs() < 1e-6);
        // Dim sprites scale with the same fade instead of losing eps
        // themselves, so overlapping dim sprites keep their sum.
        assert!((s[1].color[0] - 0.1 * f).abs() < 1e-6);
        for _ in 0..20 {
            t.advance(0.5, &[]);
        }
        assert!(t.sprites().is_empty());
    }

    #[test]
    fn accumulate_keeps_history_and_replace_drops_it() {
        let mut acc = Trail::new(TrailMode::Accumulate);
        acc.advance(0.9, &[sprite(1.0)]);
        assert_eq!(acc.advance(0.9, &[sprite(1.0)]).len(), 2);

        let mut rep = Trail::new(TrailMode::Replace);
        rep.advance(0.9, &[sprite(1.0)]);
        assert_eq!(rep.advance(0.9, &[sprite(1.0)]).len(), 1);
        // OFF frames (no new sprite) keep fading the last disc.
        assert_eq!(rep.advance(0.9, &[]).len(), 1);
        assert!(rep.sprites()[0].color[0] < 1.0);
    }

    #[test]
    fn zero_keep_wipes_every_frame() {
        let mut t = Trail::new(TrailMode::Accumulate);
        t.advance(0.0, &[sprite(1.0)]);
        assert_eq!(t.advance(0.0, &[sprite(1.0)]).len(), 1);
    }

    #[test]
    fn frozen_time_is_bounded() {
        let mut t = Trail::new(TrailMode::Accumulate);
        let mut max = 0;
        for _ in 0..5000 {
            max = max.max(t.advance(1.0, &[sprite(1.0)]).len());
        }
        assert!(max <= 2049, "{max}");
    }
}
