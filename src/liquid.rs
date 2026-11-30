//! Apple-style Liquid Glass configuration backed by `liquid-rust` (al1h3n).
//! Holds all user-tunable optical, lighting, tone, and accessibility parameters,
//! resolves them through `liquid_rust::Material::resolve_for`, and persists them
//! in `eframe::Storage`.

use liquid_rust::{Appearance, Color, Material, ResolvedMaterial};

/// Built-in Liquid Glass material presets from `liquid-rust`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum LiquidPreset {
    #[default]
    Regular,
    Clear,
    ClearBar,
    Tinted,
}

impl LiquidPreset {
    pub const ALL: [Self; 4] = [Self::Regular, Self::Clear, Self::ClearBar, Self::Tinted];

    pub fn key(self) -> &'static str {
        match self {
            Self::Regular => "regular",
            Self::Clear => "clear",
            Self::ClearBar => "clear_bar",
            Self::Tinted => "tinted",
        }
    }

    pub fn from_key(s: &str) -> Self {
        match s.trim() {
            "clear" => Self::Clear,
            "clear_bar" => Self::ClearBar,
            "tinted" => Self::Tinted,
            _ => Self::Regular,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Regular => crate::tr!("settings-liquid-preset-regular"),
            Self::Clear => crate::tr!("settings-liquid-preset-clear"),
            Self::ClearBar => crate::tr!("settings-liquid-preset-clear-bar"),
            Self::Tinted => crate::tr!("settings-liquid-preset-tinted"),
        }
    }
}

/// Complete user-customizable Liquid Glass settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LiquidConfig {
    /// Base material preset (`Regular`, `Clear`, `ClearBar`, `Tinted`).
    pub preset: LiquidPreset,
    /// Bevel displacement strength (`0.0..=1.0`).
    pub refraction: f32,
    /// Bevel width in points (`4.0..=60.0`).
    pub depth: f32,
    /// Chromatic dispersion inside the bevel (`0.0..=1.0`).
    pub dispersion: f32,
    /// Backdrop frost blur radius in points (`0.0..=40.0`).
    pub frost: f32,
    /// Specular rim light splay around the edges (`0.0..=1.0`).
    pub splay: f32,
    /// Specular rim light strength (`0.0..=1.0`).
    pub specular: f32,
    /// Bright inner rim strength (`0.0..=0.5`).
    pub rim: f32,
    /// Soft inner shade under the lit edge (`0.0..=0.3`).
    pub rim_shade: f32,
    /// Crisp 1.25 pt inner hairline (`0.0..=0.5`).
    pub hairline: f32,
    /// Darkened outer hairline edge (`0.0..=1.0`).
    pub edge: f32,
    /// Localized backdrop dimming behind glass (`0.0..=0.8`).
    pub dim: f32,
    /// iOS 27 transparency slider: `0.0` = ultra clear, `0.5` = default, `1.0` = fully tinted.
    pub transparency: f32,
    /// Directional light angle in degrees (`0.0..=360.0`, `45.0` = top-left).
    pub light_angle: f32,
    /// Whether stained-glass OKLab tinting is enabled.
    pub tint_enabled: bool,
    /// sRGB tint colour `[r, g, b]`.
    pub tint_color: [u8; 3],
    /// Tint strength (`0.0..=1.0`).
    pub tint_strength: f32,
    /// Small adaptive glass flips light/dark with content behind it.
    pub adapt_to_content: bool,
    /// Accessibility: frostier, more opaque glass.
    pub reduce_transparency: bool,
    /// Accessibility: stronger edges and contrasting border.
    pub increase_contrast: bool,
}

impl Default for LiquidConfig {
    fn default() -> Self {
        let mut cfg = Self {
            preset: LiquidPreset::Regular,
            refraction: 0.70,
            depth: 30.0,
            dispersion: 0.20,
            frost: 10.0,
            splay: 0.20,
            specular: 0.30,
            rim: 0.157,
            rim_shade: 0.05,
            hairline: 0.0,
            edge: 0.20,
            dim: 0.0,
            transparency: 0.50,
            light_angle: 45.0,
            tint_enabled: false,
            tint_color: [0x00, 0x88, 0xFF],
            tint_strength: 0.45,
            adapt_to_content: true,
            reduce_transparency: false,
            increase_contrast: false,
        };
        cfg.apply_preset(LiquidPreset::Regular);
        cfg
    }
}

impl LiquidConfig {
    /// Applies one of `liquid-rust`'s built-in Apple presets to the material knobs.
    pub fn apply_preset(&mut self, preset: LiquidPreset) {
        self.preset = preset;
        let m = match preset {
            LiquidPreset::Regular => Material::regular(),
            LiquidPreset::Clear => Material::clear(),
            LiquidPreset::ClearBar => Material::clear_bar(),
            LiquidPreset::Tinted => Material::tinted(self.tint_liquid_color()),
        };
        self.refraction = m.refraction;
        self.depth = m.depth;
        self.dispersion = m.dispersion;
        self.frost = m.frost;
        self.splay = m.splay;
        self.specular = m.specular;
        self.rim = m.rim;
        self.rim_shade = m.rim_shade;
        self.hairline = m.hairline;
        self.edge = m.edge;
        self.dim = m.dim;
        self.tint_enabled = preset == LiquidPreset::Tinted;
    }

    /// Converts the configured tint RGB + strength into a `liquid_rust::Color`.
    pub fn tint_liquid_color(&self) -> Color {
        Color {
            r: self.tint_color[0] as f32 / 255.0,
            g: self.tint_color[1] as f32 / 255.0,
            b: self.tint_color[2] as f32 / 255.0,
            a: self.tint_strength.clamp(0.0, 1.0),
        }
    }

    /// Builds a `liquid_rust::Material` combining the active preset's tones with all user knobs.
    pub fn to_material(&self) -> Material {
        let base = match self.preset {
            LiquidPreset::Regular => Material::regular(),
            LiquidPreset::Clear => Material::clear(),
            LiquidPreset::ClearBar => Material::clear_bar(),
            LiquidPreset::Tinted => Material::tinted(self.tint_liquid_color()),
        };
        Material {
            refraction: self.refraction.clamp(0.0, 1.0),
            depth: self.depth.clamp(4.0, 60.0),
            dispersion: self.dispersion.clamp(0.0, 1.0),
            frost: self.frost.clamp(0.0, 40.0),
            splay: self.splay.clamp(0.0, 1.0),
            specular: self.specular.clamp(0.0, 1.0),
            rim: self.rim.clamp(0.0, 0.5),
            rim_shade: self.rim_shade.clamp(0.0, 0.3),
            hairline: self.hairline.clamp(0.0, 0.5),
            edge: self.edge.clamp(0.0, 1.0),
            dim: self.dim.clamp(0.0, 0.8),
            tint: if self.tint_enabled && self.tint_strength > 0.001 {
                Some(self.tint_liquid_color())
            } else {
                None
            },
            ..base
        }
    }

    /// Builds a `liquid_rust::Appearance` for the current theme mode.
    pub fn to_appearance(&self, dark: bool) -> Appearance {
        Appearance {
            dark,
            transparency: self.transparency.clamp(0.0, 1.0),
            reduce_transparency: self.reduce_transparency,
            increase_contrast: self.increase_contrast,
            reduce_motion: false,
            adapt_to_content: self.adapt_to_content,
        }
    }

    /// Resolves the material for an element of `min_side` points in light or dark mode.
    pub fn resolve(&self, min_side: f32, dark: bool) -> ResolvedMaterial {
        self.to_material().resolve_for(min_side, &self.to_appearance(dark))
    }

    /// Unit vector pointing toward the directional light in OpenGL screen space (Y-up).
    /// `45°` points toward top-left `(-0.707, +0.707)`, matching Apple's Liquid Glass kit.
    pub fn light_dir(&self) -> [f32; 2] {
        let rad = self.light_angle.to_radians();
        [-rad.cos(), rad.sin()]
    }

    /// Loads saved Liquid Glass settings from storage, clamping out-of-range values.
    pub fn load(get: impl Fn(&str) -> Option<String>) -> Self {
        let mut cfg = Self::default();
        if let Some(p) = get("liquid_preset") {
            cfg.apply_preset(LiquidPreset::from_key(&p));
        }
        let f = |k: &str, cur: f32, lo: f32, hi: f32| {
            get(k).and_then(|v| v.parse::<f32>().ok()).map(|v| v.clamp(lo, hi)).unwrap_or(cur)
        };
        let b = |k: &str, cur: bool| get(k).map(|v| v == "1").unwrap_or(cur);
        cfg.refraction = f("liquid_refraction", cfg.refraction, 0.0, 1.0);
        cfg.depth = f("liquid_depth", cfg.depth, 4.0, 60.0);
        cfg.dispersion = f("liquid_dispersion", cfg.dispersion, 0.0, 1.0);
        cfg.frost = f("liquid_frost", cfg.frost, 0.0, 40.0);
        cfg.splay = f("liquid_splay", cfg.splay, 0.0, 1.0);
        cfg.specular = f("liquid_specular", cfg.specular, 0.0, 1.0);
        cfg.rim = f("liquid_rim", cfg.rim, 0.0, 0.5);
        cfg.rim_shade = f("liquid_rim_shade", cfg.rim_shade, 0.0, 0.3);
        cfg.hairline = f("liquid_hairline", cfg.hairline, 0.0, 0.5);
        cfg.edge = f("liquid_edge", cfg.edge, 0.0, 1.0);
        cfg.dim = f("liquid_dim", cfg.dim, 0.0, 0.8);
        cfg.transparency = f("liquid_transparency", cfg.transparency, 0.0, 1.0);
        cfg.light_angle = f("liquid_light_angle", cfg.light_angle, 0.0, 360.0);
        cfg.tint_enabled = b("liquid_tint_enabled", cfg.tint_enabled);
        if let Some(hex) = get("liquid_tint_color")
            && let Some(c) = crate::preset::hex(&hex)
        {
            cfg.tint_color = [c.r(), c.g(), c.b()];
        }
        cfg.tint_strength = f("liquid_tint_strength", cfg.tint_strength, 0.0, 1.0);
        cfg.adapt_to_content = b("liquid_adapt_to_content", cfg.adapt_to_content);
        cfg.reduce_transparency = b("liquid_reduce_transparency", cfg.reduce_transparency);
        cfg.increase_contrast = b("liquid_increase_contrast", cfg.increase_contrast);
        cfg
    }

    /// Persists all Liquid Glass settings to `eframe::Storage`.
    pub fn save(&self, storage: &mut dyn eframe::Storage) {
        let b = |v: bool| if v { "1" } else { "0" }.to_owned();
        storage.set_string("liquid_preset", self.preset.key().to_owned());
        storage.set_string("liquid_refraction", format!("{:.3}", self.refraction));
        storage.set_string("liquid_depth", format!("{:.1}", self.depth));
        storage.set_string("liquid_dispersion", format!("{:.3}", self.dispersion));
        storage.set_string("liquid_frost", format!("{:.1}", self.frost));
        storage.set_string("liquid_splay", format!("{:.3}", self.splay));
        storage.set_string("liquid_specular", format!("{:.3}", self.specular));
        storage.set_string("liquid_rim", format!("{:.3}", self.rim));
        storage.set_string("liquid_rim_shade", format!("{:.3}", self.rim_shade));
        storage.set_string("liquid_hairline", format!("{:.3}", self.hairline));
        storage.set_string("liquid_edge", format!("{:.3}", self.edge));
        storage.set_string("liquid_dim", format!("{:.3}", self.dim));
        storage.set_string("liquid_transparency", format!("{:.3}", self.transparency));
        storage.set_string("liquid_light_angle", format!("{:.0}", self.light_angle));
        storage.set_string("liquid_tint_enabled", b(self.tint_enabled));
        storage.set_string(
            "liquid_tint_color",
            format!("#{:02x}{:02x}{:02x}", self.tint_color[0], self.tint_color[1], self.tint_color[2]),
        );
        storage.set_string("liquid_tint_strength", format!("{:.3}", self.tint_strength));
        storage.set_string("liquid_adapt_to_content", b(self.adapt_to_content));
        storage.set_string("liquid_reduce_transparency", b(self.reduce_transparency));
        storage.set_string("liquid_increase_contrast", b(self.increase_contrast));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_match_liquid_rust_materials() {
        let mut cfg = LiquidConfig::default();
        cfg.apply_preset(LiquidPreset::Clear);
        assert_eq!(cfg.frost, Material::clear().frost);
        assert_eq!(cfg.specular, Material::clear().specular);
        cfg.apply_preset(LiquidPreset::ClearBar);
        assert_eq!(cfg.hairline, Material::clear_bar().hairline);
        cfg.apply_preset(LiquidPreset::Tinted);
        assert!(cfg.tint_enabled);
        assert!(cfg.to_material().tint.is_some());
    }
}
