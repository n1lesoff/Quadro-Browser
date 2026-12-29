//! Цветовые темы. По DESIGN.md у темы меняются три фирменных цвета и порядок
//! «светлый → насыщенный → глубокий»; фон подбирается к ним в тон.

use serde_json::{json, Value};

pub struct Palette {
    pub id: &'static str,
    pub name: &'static str,
    pub c: [[u8; 3]; 3],
    pub ink: [u8; 3],
    pub sheet: [u8; 3],
    /// Сила свечения.
    pub glow: f64,
}

pub const PALETTES: [Palette; 5] = [
    Palette { id: "quadro", name: "Quadro", c: [[31, 209, 255], [47, 123, 255], [155, 77, 255]], ink: [7, 10, 28], sheet: [18, 24, 58], glow: 1.0 },
    Palette { id: "midnight", name: "Полночь", c: [[122, 160, 255], [63, 107, 224], [107, 79, 208]], ink: [5, 6, 12], sheet: [15, 18, 30], glow: 0.22 },
    Palette { id: "aurora", name: "Аврора", c: [[77, 240, 184], [14, 138, 122], [43, 111, 224]], ink: [4, 15, 18], sheet: [11, 36, 42], glow: 0.85 },
    Palette { id: "sunset", name: "Закат", c: [[255, 179, 107], [222, 56, 98], [163, 59, 224]], ink: [21, 8, 18], sheet: [44, 19, 38], glow: 0.85 },
    Palette { id: "orchid", name: "Орхидея", c: [[255, 154, 213], [190, 60, 190], [107, 69, 232]], ink: [16, 8, 25], sheet: [37, 20, 57], glow: 0.85 },
];

pub fn get(id: &str) -> &'static Palette {
    PALETTES.iter().find(|p| p.id == id).unwrap_or(&PALETTES[0])
}

impl Palette {
    pub fn json(&self) -> Value {
        json!({"id": self.id, "name": self.name, "c": self.c, "ink": self.ink, "sheet": self.sheet, "glow": self.glow})
    }
}

#[cfg(test)]
mod tests {
    fn lum(c: [u8; 3]) -> f64 {
        let f = |x: u8| {
            let x = x as f64 / 255.0;
            if x <= 0.03928 { x / 12.92 } else { ((x + 0.055) / 1.055).powf(2.4) }
        };
        0.2126 * f(c[0]) + 0.7152 * f(c[1]) + 0.0722 * f(c[2])
    }
    fn contrast(a: [u8; 3], b: [u8; 3]) -> f64 {
        let (a, b) = (lum(a), lum(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }
    #[test]
    fn readable() {
        for p in &super::PALETTES {
            // Белый на кнопке: не хуже, чем в исходном гайде (3,9:1).
            assert!(contrast([255; 3], p.c[1]) >= 3.85, "{} {}", p.id, contrast([255; 3], p.c[1]));
            assert!(contrast([255; 3], p.c[2]) >= 3.85, "{}", p.id);
            for bg in [p.ink, p.sheet] {
                assert!(contrast([167, 176, 214], bg) >= 7.0, "{} dim", p.id);
                assert!(contrast([125, 135, 182], bg) >= 4.4, "{} muted {}", p.id, contrast([125, 135, 182], bg));
            }
        }
    }
}
