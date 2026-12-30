//! One animation clock for everything: tracks, presence, choreography and traces read it, so slow
//! motion is truthful.

/// Animation time `τ = base + (host − anchor) · scale`, re-anchored whenever the scale changes so
/// running animations continue from where they are.
///
/// Call [`Clock::frame`] with the display link's **target presentation timestamp**, so a late frame
/// still lands on the right pose. Tests and offline renders step a [`ManualClock`] instead.
#[derive(Clone, Copy, Debug)]
pub struct Clock {
    base: f64,
    /// Host time at which τ was `base`. None until the first frame after creation or a seek, so
    /// that frame shows `base` exactly.
    anchor: Option<f64>,
    scale: f64,
    paused: bool,
    frame: u64,
    now: f64,
}

impl Clock {
    /// Driven by host timestamps (seconds, any epoch).
    pub fn display() -> Clock {
        Clock { base: 0.0, anchor: None, scale: 1.0, paused: false, frame: 0, now: 0.0 }
    }

    /// Animation time for a host timestamp, without advancing.
    pub fn time_at(&self, host: f64) -> f64 {
        match self.anchor {
            Some(anchor) if !self.paused => self.base + (host - anchor) * self.scale,
            _ => self.base,
        }
    }

    /// Advances to the frame presented at host time `host` and returns τ.
    pub fn frame(&mut self, host: f64) -> f64 {
        self.anchor.get_or_insert(host);
        self.now = self.time_at(host);
        self.frame += 1;
        self.now
    }

    /// Jumps to τ = `t` (scrubbing, deterministic tests).
    pub fn seek(&mut self, t: f64) {
        self.base = t;
        self.now = t;
        self.anchor = None;
    }

    /// Slow motion (< 1) or fast-forward (> 1), clamped to [0.02, 4]. Re-anchors at `host`.
    pub fn set_scale(&mut self, scale: f64, host: f64) {
        let scale = scale.clamp(0.02, 4.0);
        if self.anchor.is_some() {
            self.base = self.time_at(host);
            self.anchor = Some(host);
        }
        self.scale = scale;
    }

    pub fn pause(&mut self, host: f64) {
        if !self.paused {
            self.base = self.time_at(host);
            self.paused = true;
        }
    }

    pub fn resume(&mut self, host: f64) {
        if self.paused {
            self.paused = false;
            self.anchor = Some(host);
        }
    }

    pub fn now(&self) -> f64 {
        self.now
    }
    pub fn scale(&self) -> f64 {
        self.scale
    }
    pub fn is_paused(&self) -> bool {
        self.paused
    }
    pub fn frame_count(&self) -> u64 {
        self.frame
    }
}

/// A manually stepped animation clock for deterministic tests and offline renders.
///
/// [`ManualClock::step`] advances by `1 / hz` seconds × scale (or nothing while paused) and
/// [`ManualClock::seek`] jumps directly to a timestamp. Kept separate from [`Clock`] so a
/// display clock can't be stepped.
#[derive(Clone, Copy, Debug)]
pub struct ManualClock {
    base: f64,
    hz: f64,
    scale: f64,
    paused: bool,
    frame: u64,
    now: f64,
}

impl ManualClock {
    /// Driven by [`ManualClock::step`] at a fixed rate, starting at τ = 0.
    ///
    /// # Panics
    ///
    /// Panics if `hz` is not finite or not greater than `0.0`.
    pub fn new(hz: f64) -> ManualClock {
        assert!(hz.is_finite() && hz > 0.0, "ManualClock::new requires a finite positive frame rate");
        ManualClock { base: 0.0, hz, scale: 1.0, paused: false, frame: 0, now: 0.0 }
    }

    /// Advances one frame (`1 / hz` seconds × scale, or nothing while paused) and returns τ.
    pub fn step(&mut self) -> f64 {
        self.frame += 1;
        if !self.paused {
            self.base += self.scale / self.hz;
        }
        self.now = self.base;
        self.now
    }

    /// Jumps to τ = `t` (scrubbing, deterministic tests).
    pub fn seek(&mut self, t: f64) {
        self.base = t;
        self.now = t;
    }

    /// Slow motion (< 1) or fast-forward (> 1), clamped to [0.02, 4].
    pub fn set_scale(&mut self, scale: f64) {
        self.scale = scale.clamp(0.02, 4.0);
    }

    pub fn pause(&mut self) {
        self.paused = true;
    }

    pub fn resume(&mut self) {
        self.paused = false;
    }

    pub fn now(&self) -> f64 {
        self.now
    }
    pub fn scale(&self) -> f64 {
        self.scale
    }
    pub fn is_paused(&self) -> bool {
        self.paused
    }
    pub fn frame_count(&self) -> u64 {
        self.frame
    }
    /// The manual frame interval (`1 / hz` seconds).
    pub fn frame_interval(&self) -> f64 {
        1.0 / self.hz
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scale_reanchors_without_a_jump() {
        let mut c = Clock::display();
        assert_eq!(c.frame(100.0), 0.0);
        assert!((c.frame(101.0) - 1.0).abs() < 1e-12);
        c.set_scale(0.5, 101.0);
        assert!((c.frame(101.0) - 1.0).abs() < 1e-12);
        assert!((c.frame(103.0) - 2.0).abs() < 1e-12);
        c.pause(103.0);
        assert!((c.frame(110.0) - 2.0).abs() < 1e-12);
        c.resume(110.0);
        assert!((c.frame(112.0) - 3.0).abs() < 1e-12);
    }

    #[test]
    fn seeks_and_pauses_hold_until_a_frame_anchors_them() {
        let mut c = Clock::display();
        // Paused before any frame: the first frame anchors, and time holds.
        c.pause(5.0);
        assert_eq!(c.frame(7.0), 0.0);
        c.resume(9.0);
        assert!((c.frame(10.0) - 1.0).abs() < 1e-12);
        c.seek(4.0);
        assert_eq!(c.time_at(50.0), 4.0, "a seek shows its time until a frame anchors it");
        assert_eq!(c.frame(50.0), 4.0);
        assert!((c.frame(50.5) - 4.5).abs() < 1e-12);
        // A seek while paused shows at once and runs from there on resume.
        c.pause(50.5);
        c.seek(2.0);
        assert_eq!(c.frame(60.0), 2.0);
        c.resume(60.0);
        assert!((c.frame(61.0) - 3.0).abs() < 1e-12);
    }

    #[test]
    fn manual_clock_steps_pauses_scales_and_seeks() {
        let mut c = ManualClock::new(120.0);
        assert!((c.frame_interval() - 1.0 / 120.0).abs() < 1e-12);
        assert_eq!(c.frame_count(), 0);
        assert_eq!(c.now(), 0.0);
        for _ in 0..60 {
            c.step();
        }
        assert_eq!(c.frame_count(), 60);
        assert!((c.now() - 0.5).abs() < 1e-9);

        c.pause();
        assert!(c.is_paused());
        assert!((c.step() - 0.5).abs() < 1e-9);
        assert_eq!(c.frame_count(), 61);

        c.resume();
        assert!(!c.is_paused());
        c.set_scale(0.5);
        assert_eq!(c.scale(), 0.5);
        assert!((c.step() - (0.5 + 0.5 / 120.0)).abs() < 1e-12);

        c.seek(2.25);
        assert_eq!(c.now(), 2.25);
    }

    #[test]
    #[should_panic]
    fn manual_clock_rejects_infinite_rate() {
        let _ = ManualClock::new(f64::INFINITY);
    }
}
