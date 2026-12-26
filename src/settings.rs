//! What the user can change, and its text form: one `name = value` per line.

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    /// Steady side wind for a middle-sized flake, px/s: left is negative, right is positive.
    pub wind: f32,
    /// How much snow is in the air, and with it how fast the drifts grow.
    pub snowfall: f32,
    /// Minutes between changes of wind and snowfall, 0 leaves them alone.
    pub weather_minutes: f32,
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
    /// Blowing snow: how much of it the wind carries, 1 is the usual amount.
    pub spray_amount: f32,
    /// Surface wind that starts to lift fresh snow, px/s; packed snow needs 1.8 times as much.
    pub spray_start: f32,
    /// How high the heavy grains hop.
    pub spray_hop: f32,
    /// Strength of the eddies that carry fine snow up, as a share of the wind.
    pub spray_lift: f32,
    /// Height at which those eddies fade out, px.
    pub spray_height: f32,
    /// From 0, where every grain flies on its own, to 1, where they rise in common puffs.
    pub spray_clumps: f32,
    /// How uneven the wind is along the screen.
    pub spray_gusts: f32,
    /// How fast grains sink.
    pub spray_fall: f32,
    /// How well dust crosses the still air behind crests, as a share of the wind.
    pub spray_sail: f32,
    /// Opacity and size, px, of the haze around every grain.
    pub spray_mist: f32,
    pub spray_mist_size: f32,
    /// Opacity of the grains themselves, and the seconds of flight their streaks show.
    pub spray_grains: f32,
    pub spray_streak: f32,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            wind: 0.0,
            snowfall: 1.0,
            weather_minutes: 0.0,
            fall_speed: 1.0,
            drifts: true,
            max_drift: 0.15,
            fill_minutes: 10.0,
            flow: 1.0,
            pack: 15.0,
            mouse_wind: true,
            through_windows: true,
            ball_wind: true,
            spray_amount: 1.0,
            spray_start: 100.0,
            spray_hop: 1.48,
            spray_lift: 1.22,
            spray_height: 82.3,
            spray_clumps: 0.0324,
            spray_gusts: 1.7,
            spray_fall: 1.03,
            spray_sail: 0.6,
            spray_mist: 0.0552,
            spray_mist_size: 30.0,
            spray_grains: 0.173,
            spray_streak: 0.00528,
        }
    }
}

impl Settings {
    /// Name, value, lowest and highest.
    fn numbers(&mut self) -> [(&'static str, &mut f32, f32, f32); 21] {
        [
            ("wind", &mut self.wind, -400.0, 400.0),
            ("snowfall", &mut self.snowfall, 0.0, 5.0),
            ("weather_minutes", &mut self.weather_minutes, 0.0, 240.0),
            ("fall_speed", &mut self.fall_speed, 0.2, 5.0),
            ("max_drift", &mut self.max_drift, 0.02, 0.5),
            ("fill_minutes", &mut self.fill_minutes, 0.1, 120.0),
            ("flow", &mut self.flow, 0.1, 4.0),
            ("pack", &mut self.pack, 2.0, 100.0),
            ("spray_amount", &mut self.spray_amount, 0.0, 4.0),
            ("spray_start", &mut self.spray_start, 20.0, 300.0),
            ("spray_hop", &mut self.spray_hop, 0.0, 4.0),
            ("spray_lift", &mut self.spray_lift, 0.0, 2.0),
            ("spray_height", &mut self.spray_height, 5.0, 250.0),
            ("spray_clumps", &mut self.spray_clumps, 0.0, 1.0),
            ("spray_gusts", &mut self.spray_gusts, 0.0, 3.0),
            ("spray_fall", &mut self.spray_fall, 0.2, 4.0),
            ("spray_sail", &mut self.spray_sail, 0.0, 1.2),
            ("spray_mist", &mut self.spray_mist, 0.0, 0.3),
            ("spray_mist_size", &mut self.spray_mist_size, 2.0, 60.0),
            ("spray_grains", &mut self.spray_grains, 0.0, 1.0),
            ("spray_streak", &mut self.spray_streak, 0.0, 0.06),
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
            let Some((name, value)) = pair(line) else { continue };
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

    /// Lines with the defaults of all settings that `text` does not name.
    pub fn missing(text: &str) -> String {
        let named: Vec<&str> = text.lines().filter_map(|l| Some(pair(l)?.0)).collect();
        let all = Self::default().to_text();
        all.split_inclusive('\n').filter(|l| pair(l).is_some_and(|(name, _)| !named.contains(&name))).collect()
    }

    pub fn to_text(mut self) -> String {
        let numbers = self.numbers().map(|(name, v, lo, hi)| format!("{name} = {v}  # {lo}..{hi}\n")).concat();
        let flags = self.flags().map(|(name, v)| format!("{name} = {v}  # true/false\n")).concat();
        numbers + &flags
    }
}

/// Name and value, without the comment.
fn pair(line: &str) -> Option<(&str, &str)> {
    let (name, value) = line.split('#').next()?.split_once('=')?;
    Some((name.trim(), value.trim()))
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
    fn only_settings_the_file_does_not_name_are_missing() {
        assert_eq!(Settings::missing(""), Settings::default().to_text());
        assert_eq!(Settings::missing(&Settings::default().to_text()), "");
        let old = "wind = -367\nflow = oops\n# snowfall = 3\n";
        let missing = Settings::missing(old);
        assert!(!missing.contains("wind = 0") && !missing.contains("flow"));
        assert!(missing.contains("snowfall = 1 ") && missing.contains("weather_minutes = 0 "));
        assert_eq!(Settings::parse(&(old.to_owned() + &missing)), Settings::parse(old));
    }

    #[test]
    fn nonsense_falls_back_and_extremes_are_clamped() {
        let s = Settings::parse("wind = 9999\nflow = NaN\npack = fast\ndrifts = maybe\nwhat = 1\n# snowfall = 3\n=\n");
        assert_eq!(s, Settings { wind: 400.0, ..Settings::default() });
    }
}
