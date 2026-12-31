//! Reading and rewriting colours: #hex, rgb(), hsl().

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rgba {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: f32,
}

impl Rgba {
    pub fn parse(s: &str) -> Option<Rgba> {
        let s = s.trim().trim_end_matches(';').trim();
        if let Some(h) = s.strip_prefix('#') {
            return Self::hex(h);
        }
        let l = s.to_ascii_lowercase();
        let (name, rest) = l.split_once('(')?;
        let body = rest.strip_suffix(')')?;
        let parts: Vec<&str> = body.split([',', ' ', '/']).filter(|p| !p.is_empty()).collect();
        if parts.len() != 3 && parts.len() != 4 {
            return None;
        }
        let a = match parts.get(3) {
            Some(p) => unit(p)?,
            None => 1.0,
        };
        match name.trim() {
            "rgb" | "rgba" => {
                let c = |p: &str| -> Option<u8> {
                    let v = match p.strip_suffix('%') {
                        Some(x) => x.parse::<f32>().ok()? * 2.55,
                        None => p.parse::<f32>().ok()?,
                    };
                    (0.0..=255.5).contains(&v).then_some(v.round() as u8)
                };
                Some(Rgba { r: c(parts[0])?, g: c(parts[1])?, b: c(parts[2])?, a })
            }
            "hsl" | "hsla" => {
                let h = parts[0].trim_end_matches("deg").parse::<f32>().ok()?;
                let s = parts[1].strip_suffix('%')?.parse::<f32>().ok()? / 100.0;
                let l = parts[2].strip_suffix('%')?.parse::<f32>().ok()? / 100.0;
                if !(0.0..=1.0).contains(&s) || !(0.0..=1.0).contains(&l) {
                    return None;
                }
                Some(Self::from_hsl(h, s, l, a))
            }
            _ => None,
        }
    }

    fn hex(h: &str) -> Option<Rgba> {
        if !h.is_ascii() || !h.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let n = |i: usize, w: usize| u8::from_str_radix(&h[i..i + w], 16).ok();
        let (r, g, b, a) = match h.len() {
            3 | 4 => {
                let d = |i| n(i, 1).map(|v| v * 17);
                (d(0)?, d(1)?, d(2)?, if h.len() == 4 { d(3)? } else { 255 })
            }
            6 | 8 => (n(0, 2)?, n(2, 2)?, n(4, 2)?, if h.len() == 8 { n(6, 2)? } else { 255 }),
            _ => return None,
        };
        Some(Rgba { r, g, b, a: a as f32 / 255.0 })
    }

    pub fn from_hsl(h: f32, s: f32, l: f32, a: f32) -> Rgba {
        let h = h.rem_euclid(360.0) / 60.0;
        let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
        let x = c * (1.0 - (h % 2.0 - 1.0).abs());
        let (r, g, b) = match h as u32 {
            0 => (c, x, 0.0),
            1 => (x, c, 0.0),
            2 => (0.0, c, x),
            3 => (0.0, x, c),
            4 => (x, 0.0, c),
            _ => (c, 0.0, x),
        };
        let m = l - c / 2.0;
        let f = |v: f32| ((v + m) * 255.0).round().clamp(0.0, 255.0) as u8;
        Rgba { r: f(r), g: f(g), b: f(b), a }
    }

    pub fn hsl(&self) -> (f32, f32, f32) {
        let (r, g, b) = (self.r as f32 / 255.0, self.g as f32 / 255.0, self.b as f32 / 255.0);
        let max = r.max(g).max(b);
        let min = r.min(g).min(b);
        let l = (max + min) / 2.0;
        let d = max - min;
        if d == 0.0 {
            return (0.0, 0.0, l);
        }
        let s = d / (1.0 - (2.0 * l - 1.0).abs());
        let h = if max == r {
            ((g - b) / d).rem_euclid(6.0)
        } else if max == g {
            (b - r) / d + 2.0
        } else {
            (r - g) / d + 4.0
        };
        (h * 60.0, s, l)
    }

    pub fn to_hex(&self) -> String {
        if self.a >= 0.999 {
            format!("#{:02X}{:02X}{:02X}", self.r, self.g, self.b)
        } else {
            format!("#{:02X}{:02X}{:02X}{:02X}", self.r, self.g, self.b, (self.a * 255.0).round() as u8)
        }
    }
    pub fn to_rgb(&self) -> String {
        if self.a >= 0.999 {
            format!("rgb({}, {}, {})", self.r, self.g, self.b)
        } else {
            format!("rgba({}, {}, {}, {})", self.r, self.g, self.b, num(self.a))
        }
    }
    pub fn to_hsl(&self) -> String {
        let (h, s, l) = self.hsl();
        let (h, s, l) = (h.round() as i32 % 360, (s * 100.0).round() as i32, (l * 100.0).round() as i32);
        if self.a >= 0.999 {
            format!("hsl({h}, {s}%, {l}%)")
        } else {
            format!("hsla({h}, {s}%, {l}%, {})", num(self.a))
        }
    }
    pub fn to_flutter(&self) -> String {
        format!("Color(0x{:02X}{:02X}{:02X}{:02X})", (self.a * 255.0).round() as u8, self.r, self.g, self.b)
    }
}

fn unit(p: &str) -> Option<f32> {
    let v = match p.strip_suffix('%') {
        Some(x) => x.parse::<f32>().ok()? / 100.0,
        None => p.parse::<f32>().ok()?,
    };
    (0.0..=1.0).contains(&v).then_some(v)
}

fn num(v: f32) -> String {
    let s = format!("{v:.2}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}
