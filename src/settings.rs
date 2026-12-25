//! What the user can change, and its text form: one `name = value` per line.

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    /// Steady side wind for a middle-sized flake, px/s: left is negative, right is positive.
    pub wind: f32,
    /// How much snow is in the air, and with it how fast the drifts grow.
    pub snowfall: f32,
    pub fall_speed: f32,
    /// Snow piles up at the bottom.
    pub drifts: bool,
    /// Full height of the drifts as a share of the screen.
    pub max_drift: f32,
    /// Minutes for a drift to cover 63 % of the way to its full height.
    pub fill_minutes: f32,
    /// How runny loose snow is.
    pub flow: f32,
    /// How fast loose snow packs, px/s.
    pub pack: f32,
    /// The mouse makes wind.
    pub mouse_wind: bool,
    /// It does so over windows too.
    pub through_windows: bool,
    /// Flying snowballs sweep the flakes along.
    pub ball_wind: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            wind: 0.0,
            snowfall: 1.0,
            fall_speed: 1.0,
            drifts: true,
            max_drift: 0.15,
            fill_minutes: 10.0,
            flow: 1.0,
            pack: 15.0,
            mouse_wind: true,
            through_windows: true,
            ball_wind: true,
        }
    }
}

impl Settings {
    /// Name, value, lowest and highest.
    fn numbers(&mut self) -> [(&'static str, &mut f32, f32, f32); 7] {
        [
            ("wind", &mut self.wind, -400.0, 400.0),
            ("snowfall", &mut self.snowfall, 0.0, 5.0),
            ("fall_speed", &mut self.fall_speed, 0.2, 5.0),
            ("max_drift", &mut self.max_drift, 0.02, 0.5),
            ("fill_minutes", &mut self.fill_minutes, 0.1, 120.0),
            ("flow", &mut self.flow, 0.1, 4.0),
            ("pack", &mut self.pack, 2.0, 100.0),
        ]
    }

    fn flags(&mut self) -> [(&'static str, &mut bool); 4] {
        [
            ("drifts", &mut self.drifts),
            ("mouse_wind", &mut self.mouse_wind),
            ("through_windows", &mut self.through_windows),
            ("ball_wind", &mut self.ball_wind),
        ]
    }

    /// Whatever is missing or makes no sense keeps its default.
    pub fn parse(text: &str) -> Self {
        let mut s = Self::default();
        for line in text.lines() {
            let Some((name, value)) = line.split('#').next().and_then(|l| l.split_once('=')) else { continue };
            let (name, value) = (name.trim(), value.trim());
            for (n, field, lo, hi) in s.numbers() {
                if n == name && let Some(v) = value.parse().ok().filter(|v: &f32| v.is_finite()) {
                    *field = v.clamp(lo, hi);
                }
            }
            for (n, field) in s.flags() {
                if n == name && let Ok(v) = value.parse() {
                    *field = v;
                }
            }
        }
        s
    }

    pub fn to_text(mut self) -> String {
        let numbers = self.numbers().map(|(name, v, lo, hi)| format!("{name} = {v}  # {lo}..{hi}\n")).concat();
        let flags = self.flags().map(|(name, v)| format!("{name} = {v}  # true/false\n")).concat();
        numbers + &flags
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_survive_the_file() {
        let s = Settings { wind: -120.5, max_drift: 0.3, drifts: false, ball_wind: false, ..Settings::default() };
        assert_eq!(Settings::parse(&s.to_text()), s);
        assert_eq!(Settings::parse(&Settings::default().to_text()), Settings::default());
    }

    #[test]
    fn nonsense_falls_back_and_extremes_are_clamped() {
        let s = Settings::parse("wind = 9999\nflow = NaN\npack = fast\ndrifts = maybe\nwhat = 1\n# snowfall = 3\n=\n");
        assert_eq!(s, Settings { wind: 400.0, ..Settings::default() });
    }
}
