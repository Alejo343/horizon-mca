//! Port fiel 1:1 de `EyeGenetics.java` de MCA Reborn `8.2.3+26.3`.
//!
//! Herencia mendeliana real de ojos con 2 loci diploides (`pigmentation` y `modifier`,
//! alelos `0..=2`), dominancia parcial en pigmentación (`0.75 * max + 0.25 * min`),
//! expresión local para `HETEROCHROMIA` (ojo izquierdo distinto al derecho) y `ALBINISM`.

use serde::{Deserialize, Serialize};

use crate::catalog::Rng64;

const GREY: u32 = 0x81909C;
const BLUE: u32 = 0x6699BE;
const GREEN: u32 = 0x70975D;
const HAZEL: u32 = 0x8E9D4C;
const AMBER: u32 = 0xC98A30;
const BROWN: u32 = 0x6B442E;
/// Color exacto de ojos con `Traits.ALBINISM` (`Genetics.java` L124).
pub const ALBINO_EYE_RGB: u32 = 0xE8A0A0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EyeLocus {
    pub first: u8,
    pub second: u8,
}

impl Default for EyeLocus {
    fn default() -> Self {
        Self { first: 1, second: 1 }
    }
}

impl EyeLocus {
    pub fn new(first: u8, second: u8) -> Self {
        Self {
            first: first.min(2),
            second: second.min(2),
        }
    }

    /// Selecciona uno de los dos alelos al azar (50/50) para transmitir a un hijo.
    pub fn sample(self, rng: &mut Rng64) -> u8 {
        if (rng.next_u64() & 1) == 0 {
            self.first
        } else {
            self.second
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EyeGenotype {
    pub pigmentation: EyeLocus,
    pub modifier: EyeLocus,
}

/// Expresión local del ojo izquierdo cuando el aldeano tiene `Traits.HETEROCHROMIA`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct EyeLocalExpression {
    pub pigmentation_offset: f32,
    pub appearance_offset: f32,
}

impl EyeGenotype {
    /// Distribución exacta de fundadores de `EyeGenetics.founder(random)`:
    /// - `pigmentation`: `0` (55%), `1` (22.5%), `2` (22.5%)
    /// - `modifier`: `0` (45%), `1` (18%), `2` (37%)
    pub fn founder(rng: &mut Rng64) -> Self {
        let sample = |r: &mut Rng64, first: f64, second: f64| -> u8 {
            let v = r.next_f32() as f64;
            if v < first {
                0
            } else if v < second {
                1
            } else {
                2
            }
        };
        Self {
            pigmentation: EyeLocus::new(sample(rng, 0.55, 0.775), sample(rng, 0.55, 0.775)),
            modifier: EyeLocus::new(sample(rng, 0.45, 0.63), sample(rng, 0.45, 0.63)),
        }
    }

    /// Herencia mendeliana exacta (`EyeGenetics.inherit`):
    /// el hijo recibe un alelo de la madre y un alelo del padre por cada locus.
    pub fn inherit(mother: Self, father: Self, rng: &mut Rng64) -> Self {
        Self {
            pigmentation: EyeLocus::new(
                mother.pigmentation.sample(rng),
                father.pigmentation.sample(rng),
            ),
            modifier: EyeLocus::new(mother.modifier.sample(rng), father.modifier.sample(rng)),
        }
    }

    pub fn local_expression(rng: &mut Rng64) -> EyeLocalExpression {
        let dir = if (rng.next_u64() & 1) == 0 { 1.0 } else { -1.0 };
        EyeLocalExpression {
            pigmentation_offset: (dir * (0.05 + 0.35 * rng.next_f32())).clamp(-0.4, 0.4),
            appearance_offset: ((rng.next_f32() - 0.5) * 0.5).clamp(-0.25, 0.25),
        }
    }

    fn pigmentation_value(self) -> f32 {
        let hi = self.pigmentation.first.max(self.pigmentation.second) as f32;
        let lo = self.pigmentation.first.min(self.pigmentation.second) as f32;
        (0.75 * hi + 0.25 * lo) / 2.0
    }

    fn modifier_value(self) -> f32 {
        (self.modifier.first as f32 + self.modifier.second as f32) / 4.0
    }

    /// Calcula el color RGB natural del iris (`EyeGenetics.resolveNatural`).
    pub fn resolve_natural(
        self,
        local: Option<EyeLocalExpression>,
        left: bool,
        albinism: bool,
    ) -> u32 {
        if albinism {
            return ALBINO_EYE_RGB;
        }
        let mut p = self.pigmentation_value();
        let mut s = self.modifier_value();
        if left
            && let Some(loc) = local
        {
            p = (p + loc.pigmentation_offset).clamp(0.0, 1.0);
            s = (s + loc.appearance_offset).clamp(0.0, 1.0);
        }
        let r = natural_channel(p as f64, s as f64, 16);
        let g = natural_channel(p as f64, s as f64, 8);
        let b = natural_channel(p as f64, s as f64, 0);
        (r << 16) | (g << 8) | b
    }
}

fn blend(first: f64, second: f64, weight: f64) -> f64 {
    first + (second - first) * weight
}

fn smooth(lower: f64, upper: f64, value: f64) -> f64 {
    let t = ((value - lower) / (upper - lower)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn natural_channel(p: f64, s: f64, shift: u32) -> u32 {
    let ch = |rgb: u32| ((rgb >> shift) & 0xFF) as f64;
    let cool = blend(ch(GREY), ch(BLUE), smooth(0.0, 0.5, s));
    let middle = blend(ch(GREEN), ch(HAZEL), smooth(0.0, 0.75, s));
    let warm = blend(ch(BROWN), ch(AMBER), smooth(0.65, 1.0, s));
    let channel = if p < 0.5 {
        blend(cool, middle, smooth(0.0, 0.5, p))
    } else if p < 0.8 {
        blend(middle, warm, smooth(0.5, 0.8, p))
    } else {
        blend(warm, ch(BROWN), smooth(0.8, 1.0, p))
    };
    (channel * (0.85 + 0.30 * p)).round().clamp(0.0, 255.0) as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mendelian_inheritance_preserves_parental_alleles() {
        let mother = EyeGenotype {
            pigmentation: EyeLocus::new(0, 0),
            modifier: EyeLocus::new(2, 2),
        };
        let father = EyeGenotype {
            pigmentation: EyeLocus::new(2, 2),
            modifier: EyeLocus::new(0, 0),
        };
        let mut rng = Rng64::new(42);
        let child = EyeGenotype::inherit(mother, father, &mut rng);
        // Debe heredar exactamente un 0 de la madre y un 2 del padre en pigmentación
        assert_eq!(child.pigmentation, EyeLocus::new(0, 2));
        assert_eq!(child.modifier, EyeLocus::new(2, 0));
    }

    #[test]
    fn albinism_overrides_eye_color_to_pink() {
        let g = EyeGenotype::default();
        assert_eq!(g.resolve_natural(None, false, true), ALBINO_EYE_RGB);
    }

    #[test]
    fn heterochromia_produces_distinct_left_and_right_eyes() {
        let mut rng = Rng64::new(77);
        let g = EyeGenotype::founder(&mut rng);
        let loc = EyeGenotype::local_expression(&mut rng);
        let right = g.resolve_natural(Some(loc), false, false);
        let left = g.resolve_natural(Some(loc), true, false);
        assert_ne!(right, left);
    }
}
