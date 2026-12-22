// SPDX-License-Identifier: MIT OR Apache-2.0
//! The unit lengths are shown and typed in. A document keeps metres whatever it is.

use serde::{Deserialize, Serialize};

/// A unit of length.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Unit {
    /// Thousandths of a metre.
    Millimetres,
    /// Hundredths of a metre.
    Centimetres,
    /// Metres.
    #[default]
    Metres,
    /// 25.4 mm.
    Inches,
    /// Twelve inches.
    Feet,
}

/// The longest text read as a length.
const LONGEST: usize = 64;

impl Unit {
    /// Every one of them.
    pub const ALL: [Unit; 5] = [
        Unit::Millimetres,
        Unit::Centimetres,
        Unit::Metres,
        Unit::Inches,
        Unit::Feet,
    ];

    /// How many metres it is.
    pub fn metres(self) -> f64 {
        match self {
            Unit::Millimetres => 0.001,
            Unit::Centimetres => 0.01,
            Unit::Metres => 1.0,
            Unit::Inches => 0.0254,
            Unit::Feet => 0.3048,
        }
    }

    /// What is written after a number.
    pub fn sign(self) -> &'static str {
        match self {
            Unit::Millimetres => "mm",
            Unit::Centimetres => "cm",
            Unit::Metres => "m",
            Unit::Inches => "in",
            Unit::Feet => "ft",
        }
    }

    /// Decimals that are worth showing.
    pub fn decimals(self) -> usize {
        match self {
            Unit::Millimetres | Unit::Centimetres => 2,
            Unit::Metres | Unit::Inches | Unit::Feet => 3,
        }
    }

    /// A length in it, with its sign.
    pub fn length(self, metres: f64) -> String {
        self.power(metres, 1, "")
    }

    /// An area in it, from square metres.
    pub fn area(self, metres: f64) -> String {
        self.power(metres, 2, "²")
    }

    /// A volume in it, from cubic metres.
    pub fn volume(self, metres: f64) -> String {
        self.power(metres, 3, "³")
    }

    /// The number of a length in it, without its sign.
    pub fn number(self, metres: f64) -> String {
        let text = self.length(metres);
        text.split(' ').next().unwrap_or_default().to_owned()
    }

    fn power(self, metres: f64, n: i32, mark: &str) -> String {
        let v = metres / self.metres().powi(n);
        // Not “-0.000”.
        let least = 0.5 * 0.1_f64.powi(self.decimals() as i32);
        let v = if v.abs() < least { 0.0 } else { v };
        format!("{v:.*} {}{mark}", self.decimals(), self.sign())
    }

    /// Reads a length into metres. A number alone is in this unit; one with a sign is in that one,
    /// and several add up, as in `1 m 20 cm` or `5' 6"`. Commas are decimal points.
    pub fn read(self, text: &str) -> Option<f64> {
        let text = text.trim().replace('−', "-").replace(',', ".");
        if text.is_empty() || text.len() > LONGEST {
            return None;
        }
        let (back, mut rest) = match text.strip_prefix('-') {
            Some(r) => (true, r.trim_start()),
            None => (false, text.strip_prefix('+').unwrap_or(&text).trim_start()),
        };
        if rest.is_empty() {
            return None;
        }
        let mut sum = 0.0;
        while !rest.is_empty() {
            let end = rest
                .find(|c: char| !(c.is_ascii_digit() || c == '.'))
                .unwrap_or(rest.len());
            let (number, after) = rest.split_at(end);
            let n: f64 = number.parse().ok()?;
            let after = after.trim_start();
            let end = after
                .find(|c: char| c.is_ascii_digit() || c == '.' || c.is_whitespace())
                .unwrap_or(after.len());
            let (sign, after) = after.split_at(end);
            let unit = match sign.to_lowercase().as_str() {
                "" => self,
                "mm" => Unit::Millimetres,
                "cm" => Unit::Centimetres,
                "m" => Unit::Metres,
                "in" | "\"" | "″" | "”" => Unit::Inches,
                "ft" | "'" | "′" | "’" => Unit::Feet,
                _ => return None,
            };
            sum += n * unit.metres();
            rest = after.trim_start();
            // Two numbers without a sign between them are a slip.
            if sign.is_empty() && !rest.is_empty() {
                return None;
            }
        }
        let v = if back { -sum } else { sum };
        v.is_finite().then_some(v)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: Option<f64>, b: f64) {
        assert!(a.is_some_and(|a| (a - b).abs() < 1e-12), "{a:?} {b}");
    }

    #[test]
    fn reads_what_people_type() {
        near(Unit::Millimetres.read("12,5"), 0.0125);
        near(Unit::Millimetres.read(" 3 cm "), 0.03);
        near(Unit::Metres.read("1 m 20 cm"), 1.2);
        near(Unit::Metres.read("5' 6\""), 1.6764);
        near(Unit::Feet.read("-2"), -0.6096);
        near(Unit::Inches.read("−1in"), -0.0254);
        near(Unit::Centimetres.read("+.5"), 0.005);
        for bad in [
            "", "-", "a", "1 2", "3 kg", "1..2", "1e5", "cm", "--1", "1-2", "é", "1é",
        ] {
            assert_eq!(Unit::Metres.read(bad), None, "{bad}");
        }
        assert_eq!(Unit::Metres.read(&"9".repeat(65)), None);
    }

    #[test]
    fn writes_and_reads_back() {
        assert_eq!(Unit::Millimetres.length(0.0254), "25.40 mm");
        assert_eq!(Unit::Metres.length(-0.0), "0.000 m");
        assert_eq!(Unit::Metres.length(-0.0001), "0.000 m");
        assert_eq!(Unit::Centimetres.area(1.0), "10000.00 cm²");
        assert_eq!(Unit::Feet.volume(0.3048_f64.powi(3)), "1.000 ft³");
        for u in Unit::ALL {
            near(u.read(&u.length(1.0)).map(|v| (v * 1e4).round()), 1e4);
        }
    }
}
