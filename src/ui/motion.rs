//! How things move. Each movement follows a spring, worked out here and handed to the
//! style sheet and the script as a curve, so that the engine can run it on the graphics
//! processor without asking a script for every picture.

#[derive(Debug, Clone, Copy)]
pub struct Spring {
    name: &'static str,
    /// Seconds one swing would take without the brakes.
    response: f64,
    /// 1 stops without passing the goal, less goes a little too far first.
    damping: f64,
}

/// From one place to another: tabs, switches, the chosen part of a row.
pub const GLIDE: Spring = Spring { name: "glide", response: 0.28, damping: 0.86 };
/// Something small opens under the pointer.
pub const POP: Spring = Spring { name: "pop", response: 0.25, damping: 0.70 };
/// Large parts, which should not draw attention to themselves.
const DRIFT: Spring = Spring { name: "drift", response: 0.44, damping: 1.0 };

const SPRINGS: [Spring; 3] = [GLIDE, POP, DRIFT];

/// Closer to the goal than this, nobody sees a difference.
const STILL: f64 = 0.002;
/// Points of the curve. The engine draws straight lines between them.
const POINTS: usize = 28;

impl Spring {
    /// Where it is after `t` seconds, from 0 to 1.
    pub fn at(&self, t: f64) -> f64 {
        let speed = std::f64::consts::TAU / self.response;
        let brake = self.damping * speed;
        let left = if self.damping < 1.0 {
            let swing = speed * (1.0 - self.damping * self.damping).sqrt();
            (swing * t).cos() + brake / swing * (swing * t).sin()
        } else {
            1.0 + brake * t
        };
        1.0 - (-brake * t).exp() * left
    }

    /// Milliseconds until it stands still.
    pub fn duration(&self) -> u32 {
        let moving = (0..2000).rev().find(|ms| (1.0 - self.at(f64::from(*ms) / 1000.0)).abs() > STILL);
        moving.unwrap_or(0) + 1
    }

    fn curve(&self) -> String {
        let seconds = f64::from(self.duration()) / 1000.0;
        let inner = (1..POINTS).map(|i| {
            let at = self.at(seconds * i as f64 / POINTS as f64);
            format!("{at:.3}").trim_end_matches('0').trim_end_matches('.').to_string()
        });
        format!("linear(0, {}, 1)", inner.collect::<Vec<_>>().join(", "))
    }
}

/// `--glide: 312ms linear(…);` and the like, for `transition` and `animation`.
pub fn css() -> String {
    let springs = SPRINGS.map(|s| format!(" --{}: {}ms {};", s.name, s.duration(), s.curve()));
    format!(":root {{{} }}\n", springs.concat())
}

/// The same for `Element.animate`.
pub fn script() -> String {
    let springs = SPRINGS.map(|s| format!("{}: {{ duration: {}, easing: '{}' }}", s.name, s.duration(), s.curve()));
    format!("{{ {} }}", springs.join(", "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn springs_start_and_end_where_they_should() {
        for spring in &SPRINGS {
            let end = f64::from(spring.duration()) / 1000.0;
            assert!(spring.at(0.0).abs() < 1e-9, "{}", spring.name);
            assert!((spring.at(end) - 1.0).abs() <= STILL, "{}", spring.name);
            assert!((120..700).contains(&spring.duration()), "{} takes {}", spring.name, spring.duration());
            let furthest = (0..2000).map(|ms| spring.at(f64::from(ms) / 1000.0)).fold(0.0, f64::max);
            assert!(furthest < 1.06, "{} goes to {furthest}", spring.name);
        }
    }

    #[test]
    fn curves_are_written_for_both() {
        assert!(css().contains("--glide: ") && css().contains("ms linear(0, "));
        assert!(script().contains("pop: { duration: "));
        assert!(!css().contains("NaN"));
    }
}
