//! Weather that changes by itself: every `weather_minutes` there is a new wind, a new snowfall or both.

use crate::settings::Settings;
use crate::sim::random;

/// How long the new weather takes to set in, s.
const SETTLE: f32 = 20.0;

pub struct Weather {
    /// Wind and snowfall from the file.
    saved: [f32; 2],
    now: [f32; 2],
    next: [f32; 2],
    /// Since the last change.
    secs: f32,
    rng: u32,
}

impl Weather {
    pub fn new(saved: &Settings, seed: u32) -> Self {
        let saved = [saved.wind, saved.snowfall];
        Weather { saved, now: saved, next: saved, secs: 0.0, rng: seed | 1 }
    }

    /// The settings from the file with the weather of the moment, `secs` after the last call.
    pub fn apply(&mut self, settings: Settings, secs: f32) -> Settings {
        let saved = [settings.wind, settings.snowfall];
        // Weather set by hand comes at once and lasts its full time.
        if settings.weather_minutes == 0.0 || saved != self.saved {
            (self.saved, self.now, self.next, self.secs) = (saved, saved, saved, 0.0);
            return settings;
        }
        self.secs += secs;
        if self.secs >= settings.weather_minutes * 60.0 {
            self.secs = 0.0;
            let what = random(&mut self.rng) * 3.0;
            // Squared, so that calm weather is more common than a blizzard.
            if what < 2.0 {
                let wind = random(&mut self.rng) * 2.0 - 1.0;
                self.next[0] = wind * wind.abs() * 400.0;
            }
            if what >= 1.0 {
                self.next[1] = random(&mut self.rng).powi(2) * 5.0;
            }
        }
        let k = -(-secs / SETTLE).exp_m1();
        for (now, next) in self.now.iter_mut().zip(self.next) {
            *now += (next - *now) * k;
        }
        Settings { wind: self.now[0], snowfall: self.now[1], ..settings }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weather_changes_on_time_smoothly_and_within_bounds() {
        let file = Settings { weather_minutes: 1.0, ..Settings::default() };
        let mut w = Weather::new(&file, 7);
        let (mut last, mut winds, mut snows, mut both) = (file, 0, 0, 0);
        for minute in 0..200 {
            let before = w.next;
            for tick in 0..60 {
                let s = w.apply(file, 1.0);
                assert!(minute > 0 || tick == 59 || s == file, "changed too early");
                assert!((s.wind - last.wind).abs() < 45.0 && (s.snowfall - last.snowfall).abs() < 0.3);
                assert!(s.wind.abs() <= 400.0 && (0.0..=5.0).contains(&s.snowfall));
                last = s;
            }
            match (w.next[0] != before[0], w.next[1] != before[1]) {
                (true, true) => both += 1,
                (true, false) => winds += 1,
                (false, true) => snows += 1,
                _ => panic!("nothing changed"),
            }
        }
        assert!(winds > 30 && snows > 30 && both > 30);
    }

    #[test]
    fn the_file_wins_over_the_weather() {
        let mut file = Settings { weather_minutes: 1.0, ..Settings::default() };
        let mut w = Weather::new(&file, 7);
        for _ in 0..300 {
            w.apply(file, 1.0);
        }
        // Another setting leaves the weather alone.
        file.flow = 2.0;
        assert_ne!(w.apply(file, 0.2), file);
        file.wind = 50.0;
        assert_eq!(w.apply(file, 0.2), file);
        for _ in 0..300 {
            w.apply(file, 1.0);
        }
        file.weather_minutes = 0.0;
        assert_eq!(w.apply(file, 0.2), file);
    }
}
