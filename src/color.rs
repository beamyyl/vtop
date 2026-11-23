//! Colors: schemes (one color, a gradient, rainbow, cycling), and fitting them to what the
//! terminal can show.

use ratatui::style::Color;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rgb(pub u8, pub u8, pub u8);

#[allow(dead_code)]
pub const WHITE: Rgb = Rgb(255, 255, 255);

impl Rgb {
    pub fn parse(s: &str) -> Option<Rgb> {
        let h = s.trim().strip_prefix('#').unwrap_or(s.trim());
        let v = |i: usize, n: usize| u8::from_str_radix(&h[i..i + n], 16).ok();
        match h.len() {
            6 => Some(Rgb(v(0, 2)?, v(2, 2)?, v(4, 2)?)),
            // #f0a → #ff00aa
            3 => Some(Rgb(v(0, 1)? * 17, v(1, 1)? * 17, v(2, 1)? * 17)),
            _ => None,
        }
    }

    pub fn hex(self) -> String {
        format!("#{:02x}{:02x}{:02x}", self.0, self.1, self.2)
    }

    pub fn lerp(self, o: Rgb, t: f32) -> Rgb {
        let t = t.clamp(0.0, 1.0);
        let m = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * t).round() as u8;
        Rgb(m(self.0, o.0), m(self.1, o.1), m(self.2, o.2))
    }

    /// A gradient's color: colors far apart in hue mix through OKLCH (pink to cyan passes
    /// through violet, not grey); close ones, or a grey, mix plainly, which keeps them brighter.
    pub fn mix(self, o: Rgb, t: f32) -> Rgb {
        let t = t.clamp(0.0, 1.0);
        let (l1, c1, h1) = self.oklch();
        let (l2, c2, h2) = o.oklch();
        let mut dh = h2 - h1;
        if dh > 180.0 {
            dh -= 360.0;
        } else if dh < -180.0 {
            dh += 360.0;
        }
        if c1 < 0.04 || c2 < 0.04 || dh.abs() < 70.0 {
            return self.lerp(o, t);
        }
        // two colorful ends: lift the middle a little, so it isn't flatter than either end
        let c = c1 + (c2 - c1) * t + 0.3 * c1.max(c2) * 4.0 * t * (1.0 - t);
        from_oklch(l1 + (l2 - l1) * t, c, h1 + dh * t)
    }

    fn oklch(self) -> (f32, f32, f32) {
        let lin = |v: u8| {
            let v = v as f32 / 255.0;
            if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
        };
        let (r, g, b) = (lin(self.0), lin(self.1), lin(self.2));
        let l = (0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b).cbrt();
        let m = (0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b).cbrt();
        let s = (0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b).cbrt();
        let ll = 0.2104542553 * l + 0.7936177850 * m - 0.0040720468 * s;
        let a = 1.9779984951 * l - 2.4285922050 * m + 0.4505937099 * s;
        let bb = 0.0259040371 * l + 0.7827717662 * m - 0.8086757660 * s;
        (ll, a.hypot(bb), (bb as f64).atan2(a as f64).to_degrees() as f32)
    }

    pub fn scale(self, f: f32) -> Rgb {
        let m = |a: u8| (a as f32 * f.clamp(0.0, 1.0)).round() as u8;
        Rgb(m(self.0), m(self.1), m(self.2))
    }
}

/// OKLCH to sRGB; too colorful to show, it gives up chroma (not lightness or hue) until it fits.
fn from_oklch(l: f32, c: f32, h: f32) -> Rgb {
    let lin = |c: f32| {
        let (a, b) = (c * h.to_radians().cos(), c * h.to_radians().sin());
        let l_ = (l + 0.3963377774 * a + 0.2158037573 * b).powi(3);
        let m_ = (l - 0.1055613458 * a - 0.0638541728 * b).powi(3);
        let s_ = (l - 0.0894841775 * a - 1.2914855480 * b).powi(3);
        [
            4.0767416621 * l_ - 3.3077115913 * m_ + 0.2309699292 * s_,
            -1.2684380046 * l_ + 2.6097574011 * m_ - 0.3413193965 * s_,
            -0.0041960863 * l_ - 0.7034186168 * m_ + 1.7076147010 * s_,
        ]
    };
    let fits = |v: [f32; 3]| v.iter().all(|x| (-0.001..=1.001).contains(x));
    let mut rgb = lin(c);
    if !fits(rgb) {
        let (mut lo, mut hi) = (0.0, c);
        for _ in 0..20 {
            let mid = (lo + hi) / 2.0;
            if fits(lin(mid)) { lo = mid } else { hi = mid }
        }
        rgb = lin(lo);
    }
    let enc = |v: f32| {
        let v = v.clamp(0.0, 1.0);
        let v = if v <= 0.0031308 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 };
        (v * 255.0).round() as u8
    };
    Rgb(enc(rgb[0]), enc(rgb[1]), enc(rgb[2]))
}

/// hue in degrees, saturation and value 0..1
pub fn hsv(h: f32, s: f32, v: f32) -> Rgb {
    let h = h.rem_euclid(360.0) / 60.0;
    let c = v * s;
    let x = c * (1.0 - (h % 2.0 - 1.0).abs());
    let (r, g, b) = match h as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = v - c;
    let f = |u: f32| ((u + m) * 255.0).round() as u8;
    Rgb(f(r), f(g), f(b))
}

#[derive(Clone, Debug, PartialEq)]
pub enum Scheme {
    Solid(Rgb),
    /// top of the screen to the bottom
    Gradient(Rgb, Rgb),
    /// every column its own hue, drifting sideways
    Rainbow,
    /// the whole screen, one hue changing over time
    Cycle,
}

/// what `c` steps through
pub const PRESETS: &[(&str, &str)] = &[
    ("green", "#00ff41"),
    ("cyan", "#00e5ff"),
    ("blue", "#3d7bff"),
    ("purple", "#a66bff"),
    ("magenta", "#ff3df2"),
    ("pink", "#ff79c6"),
    ("red", "#ff3b3b"),
    ("orange", "#ff9e3b"),
    ("yellow", "#ffe83b"),
    ("white", "#d8d8d8"),
    ("rainbow", "rainbow"),
    ("cycle", "cycle"),
    ("vaporwave", "#ff71ce:#01cdfe"),
    ("sunset", "#ff5f6d:#ffc371"),
    ("ocean", "#00c6ff:#0040ff"),
    ("toxic", "#d4ff00:#00ff9d"),
    ("fire", "#ffe000:#ff1e00"),
    ("ice", "#ffffff:#5ec8ff"),
];

impl Scheme {
    /// a preset name, `rainbow`, `cycle`, `#rrggbb`, or a gradient `#top:#bottom`
    pub fn parse(s: &str) -> Option<Scheme> {
        let s = s.trim().to_ascii_lowercase();
        let def = PRESETS.iter().find(|(n, _)| *n == s).map(|(_, d)| d.to_string()).unwrap_or(s);
        match def.as_str() {
            "rainbow" => Some(Scheme::Rainbow),
            "cycle" | "rgb" => Some(Scheme::Cycle),
            d => match d.split_once(':') {
                Some((a, b)) => Some(Scheme::Gradient(Rgb::parse(a)?, Rgb::parse(b)?)),
                None => Some(Scheme::Solid(Rgb::parse(d)?)),
            },
        }
    }

    /// the color at column x, row y (as fractions of the screen), at time t (s)
    pub fn at(&self, fx: f32, fy: f32, t: f32, hue_speed: f32) -> Rgb {
        match *self {
            Scheme::Solid(c) => c,
            Scheme::Gradient(a, b) => a.mix(b, fy),
            Scheme::Rainbow => hsv(fx * 360.0 + t * hue_speed, 0.85, 1.0),
            Scheme::Cycle => hsv(t * hue_speed, 0.85, 1.0),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColorMode {
    /// 24-bit color, smooth fading
    Truecolor,
    /// the 256-color palette
    Palette256,
    /// the terminal's own 16 colors, so the rain follows your rice's theme (pywal & co.)
    Term,
}

impl ColorMode {
    pub fn parse(s: &str) -> Option<ColorMode> {
        match s {
            "truecolor" | "24bit" | "rgb" => Some(ColorMode::Truecolor),
            "256" => Some(ColorMode::Palette256),
            "term" | "16" | "ansi" => Some(ColorMode::Term),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            ColorMode::Truecolor => "truecolor",
            ColorMode::Palette256 => "256",
            ColorMode::Term => "term",
        }
    }

    /// what the terminal says it supports
    pub fn detect() -> ColorMode {
        let ct = std::env::var("COLORTERM").unwrap_or_default();
        if ct.contains("truecolor") || ct.contains("24bit") {
            ColorMode::Truecolor
        } else {
            ColorMode::Palette256
        }
    }
}

/// Fit a color to the terminal. `level` (0..1) is how bright the cell is, used by `term` mode,
/// which can't dim an arbitrary color and picks normal / bright / dim variants instead.
pub fn to_term(c: Rgb, mode: ColorMode, level: f32) -> (Color, bool) {
    match mode {
        ColorMode::Truecolor => (Color::Rgb(c.0, c.1, c.2), false),
        ColorMode::Palette256 => (Color::Indexed(to_256(c)), false),
        ColorMode::Term => {
            let (normal, bright) = nearest_ansi(c);
            if level > 0.75 {
                (bright, false)
            } else {
                // the dimmest part of the trail: normal color, dimmed
                (normal, level < 0.35)
            }
        }
    }
}

fn to_256(c: Rgb) -> u8 {
    let q = |v: u8| ((v as u16 * 5 + 127) / 255) as u8;
    let (r, g, b) = (q(c.0), q(c.1), q(c.2));
    // greys look better from the grey ramp
    if r == g && g == b {
        let avg = (c.0 as u16 + c.1 as u16 + c.2 as u16) / 3;
        if avg < 8 {
            return 16;
        }
        if avg > 238 {
            return 231;
        }
        return 232 + ((avg - 8) / 10).min(23) as u8;
    }
    16 + 36 * r + 6 * g + b
}

/// The ANSI color nearest in hue, as (normal, bright).
fn nearest_ansi(c: Rgb) -> (Color, Color) {
    let (r, g, b) = (c.0 as f32, c.1 as f32, c.2 as f32);
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    if max - min < 40.0 {
        return if max < 100.0 { (Color::DarkGray, Color::Gray) } else { (Color::Gray, Color::White) };
    }
    // which channels are "on"
    let on = |v: f32| v >= min + (max - min) * 0.5;
    match (on(r), on(g), on(b)) {
        (true, false, false) => (Color::Red, Color::LightRed),
        (false, true, false) => (Color::Green, Color::LightGreen),
        (false, false, true) => (Color::Blue, Color::LightBlue),
        (true, true, false) => (Color::Yellow, Color::LightYellow),
        (false, true, true) => (Color::Cyan, Color::LightCyan),
        (true, false, true) => (Color::Magenta, Color::LightMagenta),
        _ => (Color::Gray, Color::White),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parsing() {
        assert_eq!(Rgb::parse("#ff0080"), Some(Rgb(255, 0, 128)));
        assert_eq!(Rgb::parse("f0a"), Some(Rgb(255, 0, 170)));
        assert_eq!(Rgb::parse("#ff00"), None);
        assert_eq!(Scheme::parse("green"), Some(Scheme::Solid(Rgb(0, 255, 65))));
        assert_eq!(Scheme::parse("#000:#fff"), Some(Scheme::Gradient(Rgb(0, 0, 0), WHITE)));
        assert_eq!(Scheme::parse("RGB"), Some(Scheme::Cycle));
        assert_eq!(Scheme::parse("nope"), None);
        for (name, _) in PRESETS {
            assert!(Scheme::parse(name).is_some(), "{name}");
        }
    }

    #[test]
    fn colors() {
        assert_eq!(hsv(0.0, 1.0, 1.0), Rgb(255, 0, 0));
        assert_eq!(hsv(120.0, 1.0, 1.0), Rgb(0, 255, 0));
        assert_eq!(hsv(-120.0, 1.0, 1.0), Rgb(0, 0, 255));
        assert_eq!(to_256(Rgb(255, 0, 0)), 196);
        assert_eq!(to_256(Rgb(0, 0, 0)), 16);
        assert_eq!(nearest_ansi(Rgb(0, 255, 65)).0, Color::Green);
        assert_eq!(nearest_ansi(Rgb(255, 121, 198)).0, Color::Magenta);
        assert_eq!(Rgb(0, 0, 0).lerp(Rgb(200, 100, 0), 0.5), Rgb(100, 50, 0));
        // OKLCH mixing: the ends come back, and pink to cyan stays colorful in the middle
        let (pink, cyan) = (Rgb(255, 113, 206), Rgb(1, 205, 254));
        for c in [pink, cyan, Rgb(255, 224, 0), WHITE] {
            let back = c.mix(c, 0.0);
            assert!((back.0 as i32 - c.0 as i32).abs() <= 1 && (back.2 as i32 - c.2 as i32).abs() <= 1, "{c:?} {back:?}");
        }
        let mid = pink.mix(cyan, 0.5);
        assert!(mid.0 > 150 && mid.2 > 230 && mid.1 <= mid.0, "{mid:?} is not violet");
        // close hues mix plainly
        assert_eq!(Rgb(255, 224, 0).mix(Rgb(255, 30, 0), 0.5), Rgb(255, 224, 0).lerp(Rgb(255, 30, 0), 0.5));
    }
}

