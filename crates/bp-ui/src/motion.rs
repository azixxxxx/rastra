//! 120Hz Bauhaus motion engine: critically-damped springs, 180ms theme crossfade,
//! LQIP optical crossfade, magnetic slider detents + haptic tick hook, and async IPC pulse.

use crate::theme::{lerp_palette, ThemePalette};

/// Critically-damped fast UI snap (`zeta = 52 / (2*sqrt(680)) = 0.997`).
pub const SNAP_FAST_K: f32 = 680.0;
pub const SNAP_FAST_C: f32 = 52.0;

/// Taut tactile morph spring (`zeta = 36 / (2*sqrt(380)) = 0.923`).
pub const TACTILE_MORPH_K: f32 = 380.0;
pub const TACTILE_MORPH_C: f32 = 36.0;

/// Optical crossfade durations (`140-180ms`).
pub const OPTICAL_FADE_THEME_SEC: f32 = 0.180;
pub const OPTICAL_FADE_LQIP_SEC: f32 = 0.160;
pub const OPTICAL_FADE_OVERLAY_SEC: f32 = 0.145;

/// Locked magnetic slider detent targets per `ADR-0006` & `docs/DESIGN.md`.
pub const DETENT_SCALE: f32 = 0.75;
pub const DETENT_SPEED: f32 = 1.0;
pub const DETENT_DENSITY: f32 = 64.0;
pub const DETENT_SPLIT: f32 = 0.50;

#[derive(Clone, Copy, Debug)]
pub struct Spring {
    pub value: f32,
    pub velocity: f32,
    pub target: f32,
    pub stiffness: f32,
    pub damping: f32,
}

impl Spring {
    pub fn new(initial: f32, stiffness: f32, damping: f32) -> Self {
        let init = if initial.is_finite() { initial } else { 0.0 };
        let k = if stiffness.is_finite() { stiffness.max(0.0) } else { SNAP_FAST_K };
        let c = if damping.is_finite() { damping.max(0.0) } else { SNAP_FAST_C };
        Self {
            value: init,
            velocity: 0.0,
            target: init,
            stiffness: k,
            damping: c,
        }
    }

    pub fn snap_fast(initial: f32) -> Self {
        Self::new(initial, SNAP_FAST_K, SNAP_FAST_C)
    }

    pub fn tactile_morph(initial: f32) -> Self {
        Self::new(initial, TACTILE_MORPH_K, TACTILE_MORPH_C)
    }

    pub fn set_target(&mut self, target: f32, reduced_motion: bool) {
        if !target.is_finite() {
            return;
        }
        self.target = target;
        if reduced_motion {
            self.value = target;
            self.velocity = 0.0;
        }
    }

    /// Advance with clamped sub-stepping for unconditionally stable 60Hz/120Hz/ProMotion playback.
    pub fn step(&mut self, dt_sec: f32, reduced_motion: bool) -> bool {
        if !self.target.is_finite() {
            self.target = 0.0;
        }
        if !self.value.is_finite() || !self.velocity.is_finite() {
            self.value = self.target;
            self.velocity = 0.0;
            return false;
        }
        if reduced_motion || !dt_sec.is_finite() {
            let changed = (self.value - self.target).abs() > 1e-4;
            self.value = self.target;
            self.velocity = 0.0;
            return changed;
        }
        let dt_total = dt_sec.clamp(0.0, 1.0 / 30.0);
        if dt_total == 0.0 {
            return !self.is_settled();
        }
        let substeps = ((dt_total / (1.0 / 240.0)).ceil() as u32).clamp(1, 8);
        let h = dt_total / substeps as f32;
        for _ in 0..substeps {
            let force = -self.stiffness * (self.value - self.target) - self.damping * self.velocity;
            self.velocity += force * h;
            self.value += self.velocity * h;
        }
        if (self.value - self.target).abs() < 0.0005 && self.velocity.abs() < 0.005 {
            self.value = self.target;
            self.velocity = 0.0;
            return false;
        }
        true
    }

    pub fn is_settled(&self) -> bool {
        (self.value - self.target).abs() < 0.0005 && self.velocity.abs() < 0.005
    }
}

/// Smooth ease-out cubic (`0..1 -> 0..1`).
pub fn ease_out_cubic(t: f32) -> f32 {
    let x = t.clamp(0.0, 1.0);
    let inv = 1.0 - x;
    1.0 - inv * inv * inv
}

/// Smooth 180ms theme palette crossfade controller.
#[derive(Clone, Copy, Debug)]
pub struct ThemeCrossfade {
    from: ThemePalette,
    to: ThemePalette,
    elapsed: f32,
    duration: f32,
}

impl ThemeCrossfade {
    pub fn new(initial: ThemePalette) -> Self {
        Self {
            from: initial,
            to: initial,
            elapsed: OPTICAL_FADE_THEME_SEC,
            duration: OPTICAL_FADE_THEME_SEC,
        }
    }

    pub fn transition_to(&mut self, next: ThemePalette, reduced_motion: bool) {
        let same_colors = self.to.id == next.id
            && self.to.is_dark == next.is_dark
            && self.to.accent == next.accent
            && self.to.glass_fill == next.glass_fill
            && self.to.ground == next.ground;
        if same_colors {
            self.to = next;
            if reduced_motion || self.elapsed >= self.duration {
                self.from = next;
                self.elapsed = self.duration;
            }
            return;
        }
        self.from = self.current();
        self.to = next;
        if reduced_motion {
            self.from = next;
            self.elapsed = self.duration;
        } else {
            self.elapsed = 0.0;
        }
    }

    pub fn step(&mut self, dt_sec: f32, reduced_motion: bool) -> bool {
        if reduced_motion {
            self.from = self.to;
            self.elapsed = self.duration;
            return false;
        }
        if !dt_sec.is_finite() {
            return self.elapsed < self.duration;
        }
        if self.elapsed < self.duration {
            self.elapsed = (self.elapsed + dt_sec.clamp(0.0, 1.0 / 30.0)).min(self.duration);
            return self.elapsed < self.duration;
        }
        false
    }

    pub fn progress(&self) -> f32 {
        ease_out_cubic(self.elapsed / self.duration.max(0.001))
    }

    pub fn current(&self) -> ThemePalette {
        lerp_palette(&self.from, &self.to, self.progress())
    }
}

/// Snap a raw slider value to `detent` when inside `radius` unless `Shift` is held.
/// Returns `(snapped_value, entered_detent_now)`.
pub fn apply_magnetic_detent(
    raw: f32,
    prev_snapped: bool,
    detent: f32,
    radius: f32,
    shift_held: bool,
) -> (f32, bool) {
    if !raw.is_finite() {
        return (detent, false);
    }
    if shift_held || radius <= 0.0 {
        return (raw, false);
    }
    if (raw - detent).abs() <= radius {
        let fire_haptic = !prev_snapped;
        (detent, fire_haptic)
    } else {
        (raw, false)
    }
}

/// Haptic hook state so dragging across a detent emits exactly ONE crisp tactile tick per entry.
#[derive(Clone, Copy, Debug, Default)]
pub struct DetentTracker {
    pub in_scale: bool,
    pub in_speed: bool,
    pub in_density: bool,
    pub in_split: bool,
}

impl DetentTracker {
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    pub fn snap_scale(&mut self, raw: f32, shift: bool, mut on_haptic: impl FnMut()) -> f32 {
        if !raw.is_finite() {
            return DETENT_SCALE;
        }
        let (v, tick) = apply_magnetic_detent(raw.clamp(0.25, 2.0), self.in_scale, DETENT_SCALE, 0.045, shift);
        self.in_scale = !shift && (v - DETENT_SCALE).abs() <= 1e-4;
        if tick { on_haptic(); }
        v
    }

    pub fn snap_speed(&mut self, raw: f32, shift: bool, mut on_haptic: impl FnMut()) -> f32 {
        if !raw.is_finite() {
            return DETENT_SPEED;
        }
        let (v, tick) = apply_magnetic_detent(raw.clamp(0.25, 2.5), self.in_speed, DETENT_SPEED, 0.06, shift);
        self.in_speed = !shift && (v - DETENT_SPEED).abs() <= 1e-4;
        if tick { on_haptic(); }
        v
    }

    pub fn snap_density(&mut self, raw: f32, shift: bool, mut on_haptic: impl FnMut()) -> f32 {
        if !raw.is_finite() {
            return DETENT_DENSITY;
        }
        let (v, tick) = apply_magnetic_detent(raw.clamp(16.0, 128.0), self.in_density, DETENT_DENSITY, 2.8, shift);
        self.in_density = !shift && (v - DETENT_DENSITY).abs() <= 1e-3;
        if tick { on_haptic(); }
        v
    }

    pub fn snap_split(&mut self, raw: f32, shift: bool, mut on_haptic: impl FnMut()) -> f32 {
        if !raw.is_finite() {
            return DETENT_SPLIT;
        }
        let (v, tick) = apply_magnetic_detent(raw.clamp(0.0, 1.0), self.in_split, DETENT_SPLIT, 0.025, shift);
        self.in_split = !shift && (v - DETENT_SPLIT).abs() <= 1e-4;
        if tick { on_haptic(); }
        v
    }
}

/// Top-level motion driver attached to `GuiState`.
#[derive(Clone, Debug)]
pub struct GuiMotion {
    /// Sliding `2px` Command Blade underline position (logical X inside Command Blade).
    pub tab_underline_x: Spring,
    /// Sliding `2px` Command Blade underline width.
    pub tab_underline_w: Spring,
    /// Animated A/B split handle visual smoothing.
    pub split_pos: Spring,
    /// Smooth Drag-and-Drop drafting overlay opacity (`0..1`).
    pub drop_overlay_alpha: Spring,
    /// Non-blocking async IPC progress bar phase (`0..1`).
    pub ipc_phase: f32,
    /// Reduced motion OS preference (`accessibilityDisplayShouldReduceMotion` / win SPI).
    pub reduced_motion: bool,
    /// Active 180ms theme crossfade.
    pub theme_fade: ThemeCrossfade,
    /// Magnetic detent latch tracker.
    pub detents: DetentTracker,
    /// Hover preview throttle timer (`>= 1.0s` before switching live hover preview).
    pub hover_item: Option<usize>,
    pub hover_asset: Option<u64>,
    pub hover_elapsed_sec: f32,
    pub hover_preview_active: Option<usize>,
    pub hover_preview_asset: Option<u64>,
}

impl GuiMotion {
    pub fn new(initial_palette: ThemePalette, reduced_motion: bool) -> Self {
        Self {
            tab_underline_x: Spring::snap_fast(0.0),
            tab_underline_w: Spring::snap_fast(54.0),
            split_pos: Spring::tactile_morph(DETENT_SPLIT),
            drop_overlay_alpha: Spring::tactile_morph(0.0),
            ipc_phase: 0.0,
            reduced_motion,
            theme_fade: ThemeCrossfade::new(initial_palette),
            detents: DetentTracker::default(),
            hover_item: None,
            hover_asset: None,
            hover_elapsed_sec: 0.0,
            hover_preview_active: None,
            hover_preview_asset: None,
        }
    }

    pub fn set_tab_target(&mut self, x: f32, w: f32) {
        self.tab_underline_x.set_target(x, self.reduced_motion);
        self.tab_underline_w.set_target(w, self.reduced_motion);
    }

    /// Update hover state for `1.0s` throttled Library live preview.
    /// Returns `Some(idx)` only on the frame the preview transitions after `1.0s`.
    pub fn tick_hover(&mut self, hovered: Option<usize>, dt_sec: f32) -> Option<usize> {
        if hovered != self.hover_item {
            self.hover_item = hovered;
            self.hover_elapsed_sec = 0.0;
            if hovered.is_none() {
                self.hover_preview_active = None;
            }
            return None;
        }
        if let Some(idx) = hovered {
            if dt_sec.is_finite() && dt_sec > 0.0 {
                self.hover_elapsed_sec += dt_sec;
            }
            if self.hover_elapsed_sec >= 1.0 && self.hover_preview_active != Some(idx) {
                self.hover_preview_active = Some(idx);
                return Some(idx);
            }
        }
        None
    }

    /// Update hover state by stable `AssetId` for `1.0s` throttled Library live preview.
    pub fn tick_hover_asset(&mut self, hovered: Option<u64>, dt_sec: f32) -> Option<u64> {
        if hovered != self.hover_asset {
            self.hover_asset = hovered;
            self.hover_elapsed_sec = 0.0;
            if hovered.is_none() {
                self.hover_preview_asset = None;
            }
            return None;
        }
        if let Some(id) = hovered {
            if dt_sec.is_finite() && dt_sec > 0.0 {
                self.hover_elapsed_sec += dt_sec;
            }
            if self.hover_elapsed_sec >= 1.0 && self.hover_preview_asset != Some(id) {
                self.hover_preview_asset = Some(id);
                return Some(id);
            }
        }
        None
    }

    /// Advance all springs & optical fades; returns `true` while another frame is needed.
    pub fn step(&mut self, dt_sec: f32, ipc_busy: bool) -> bool {
        let a = self.tab_underline_x.step(dt_sec, self.reduced_motion);
        let b = self.tab_underline_w.step(dt_sec, self.reduced_motion);
        let c = self.split_pos.step(dt_sec, self.reduced_motion);
        let d = self.drop_overlay_alpha.step(dt_sec, self.reduced_motion);
        let e = self.theme_fade.step(dt_sec, self.reduced_motion);
        if ipc_busy {
            if self.reduced_motion {
                self.ipc_phase = 0.5;
            } else {
                let dt = if dt_sec.is_finite() { dt_sec.clamp(0.0, 0.05) } else { 0.0 };
                self.ipc_phase = (self.ipc_phase + dt * 0.70) % 1.0;
            }
        } else {
            self.ipc_phase = 0.0;
        }
        a || b || c || d || e || (ipc_busy && !self.reduced_motion)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::{theme_palette, ThemeId};

    #[test]
    fn calm_ipc_phase_rate_and_reduced_motion_fallback() {
        let pal = theme_palette(ThemeId::TwilightSlate);
        let mut m = GuiMotion::new(pal, false);
        assert!(m.step(0.05, true));
        assert!(
            (m.ipc_phase - 0.035).abs() < 1e-5,
            "expected calm 0.70 Hz ipc_phase increment (0.035), got {}",
            m.ipc_phase
        );
        assert!(!m.step(0.05, false));
        assert_eq!(m.ipc_phase, 0.0);

        let mut reduced = GuiMotion::new(pal, true);
        assert!(!reduced.step(0.05, true));
        assert!((reduced.ipc_phase - 0.5).abs() < 1e-5);
    }
}
