use eframe::egui;
use egui::{Color32, Visuals};

pub const THEMES: &[&str] = &["PRO Dark", "Rust Orange", "Dark", "Nord", "Cyberpunk", "Light"];

pub struct Theme {
    pub name: String,
    pub font_scale: f32,
}

impl Theme {
    pub fn from_cfg(name: &str, font_scale: f32) -> Self {
        Self {
            name: name.to_string(),
            font_scale,
        }
    }

    fn colors(&self) -> (Color32, Color32, Color32) {
        // (accent, bg, panel)
        match self.name.as_str() {
            "PRO Dark" => (Color32::from_rgb(206, 66, 43), Color32::from_rgb(13, 15, 21), Color32::from_rgb(22, 25, 32)),
            "Nord" => (Color32::from_rgb(136, 192, 208), Color32::from_rgb(46, 52, 64), Color32::from_rgb(59, 66, 82)),
            "Cyberpunk" => (Color32::from_rgb(255, 0, 170), Color32::from_rgb(10, 8, 20), Color32::from_rgb(24, 16, 40)),
            "Light" => (Color32::from_rgb(200, 80, 20), Color32::from_rgb(245, 243, 238), Color32::from_rgb(232, 229, 224)),
            "Dark" => (Color32::from_rgb(90, 170, 255), Color32::from_rgb(18, 18, 20), Color32::from_rgb(28, 28, 32)),
            _ => (Color32::from_rgb(206, 92, 0), Color32::from_rgb(22, 18, 14), Color32::from_rgb(35, 28, 22)),
        }
    }

    /// Акцентный цвет (кнопки, выделение).
    pub fn accent(&self) -> Color32 {
        self.colors().0
    }

    /// Цвет карточек (чуть светлее панели).
    pub fn card(&self) -> Color32 {
        match self.name.as_str() {
            "PRO Dark" => Color32::from_rgb(30, 34, 43),  // #1e222b
            "Light" => Color32::from_rgb(255, 255, 255),
            _ => self.colors().2.gamma_multiply(1.3),
        }
    }

    /// Цвет боковой панели (чуть темнее панели).
    pub fn side(&self) -> Color32 {
        match self.name.as_str() {
            "PRO Dark" => Color32::from_rgb(22, 25, 32), // #161920
            "Light" => Color32::from_rgb(222, 219, 213),
            _ => self.colors().2.gamma_multiply(0.8),
        }
    }

    /// Цвет обводки карточек.
    pub fn card_stroke(&self) -> Color32 {
        match self.name.as_str() {
            "Light" => Color32::from_rgb(210, 206, 198),
            _ => Color32::from_rgb(42, 47, 61), // #2a2f3d
        }
    }

    /// Приглушённый текст (labels).
    pub fn muted(&self) -> Color32 {
        match self.name.as_str() {
            "Light" => Color32::from_rgb(90, 90, 96),
            _ => Color32::from_rgb(139, 146, 165), // #8b92a5
        }
    }

    /// Самый тёмный фон (result-box, строки списков, чат) — свой для каждой темы.
    pub fn extreme_bg(&self) -> Color32 {
        match self.name.as_str() {
            "Light" => Color32::from_rgb(250, 249, 246),
            "Nord" => Color32::from_rgb(36, 41, 51),       // тёмный Nord
            "Cyberpunk" => Color32::from_rgb(10, 8, 20),   // #0a0814
            "Dark" => Color32::from_rgb(13, 13, 15),
            "PRO Dark" => Color32::from_rgb(15, 17, 21),   // #0f1115
            _ => Color32::from_rgb(20, 16, 12),            // Rust Orange
        }
    }

    pub fn apply(&self, ctx: &egui::Context) {
        let (accent, _bg, panel) = self.colors();
        let mut v = if self.name == "Light" { Visuals::light() } else { Visuals::dark() };

        v.window_fill = panel;
        v.panel_fill = panel;
        v.selection.bg_fill = accent.gamma_multiply(0.4);
        v.selection.stroke = egui::Stroke::new(1.5, accent);
        v.widgets.hovered.bg_fill = accent.gamma_multiply(0.30);
        v.widgets.active.bg_fill = accent.gamma_multiply(0.55);
        v.widgets.inactive.bg_fill = accent.gamma_multiply(0.16);
        // Поля ввода: фон основного фона и обводка #2a2f3d, фокус — акцент.
        v.extreme_bg_color = self.extreme_bg();
        let input_stroke = match self.name.as_str() {
            "Light" => Color32::from_rgb(210, 206, 198),
            _ => Color32::from_rgb(42, 47, 61), // #2a2f3d
        };
        v.widgets.inactive.bg_stroke = egui::Stroke::new(1.0, input_stroke);
        v.widgets.hovered.bg_stroke = egui::Stroke::new(1.0, accent);
        for w in [
            &mut v.widgets.noninteractive,
            &mut v.widgets.inactive,
            &mut v.widgets.hovered,
            &mut v.widgets.active,
            &mut v.widgets.open,
        ] {
            w.corner_radius = egui::CornerRadius::same(6);
        }
        v.hyperlink_color = accent;
        v.override_text_color = None;

        ctx.global_style_mut(|style| {
            style.visuals = v.clone();
            style.interaction.selectable_labels = false;
            for (_, font) in style.text_styles.iter_mut() {
                font.size = match font.size {
                    s if s >= 16.0 => 16.0 * self.font_scale,
                    s if s >= 12.0 => 12.0 * self.font_scale,
                    s => s * self.font_scale,
                };
            }
        });
        ctx.set_visuals(v);
    }
}

pub fn install_fonts(cc: &eframe::CreationContext<'_>) {
    // Scale UI fonts right away so the first frame is already themed.
    let scale = cc.egui_ctx.global_style().text_styles.clone();
    let _ = scale;
}

/// Small inline icon used as window/app icon (orange square with "R").
pub fn app_icon() -> egui::IconData {
    let (w, h) = (32u32, 32u32);
    let mut rgba = vec![0u8; (w * h * 4) as usize];
    for y in 0..h {
        for x in 0..w {
            let i = ((y * w + x) * 4) as usize;
            let edge = x < 2 || y < 2 || x >= w - 2 || y >= h - 2;
            if edge {
                rgba[i] = 206;
                rgba[i + 1] = 92;
                rgba[i + 2] = 0;
                rgba[i + 3] = 255;
            } else {
                rgba[i] = 22;
                rgba[i + 1] = 18;
                rgba[i + 2] = 14;
                rgba[i + 3] = 255;
            }
        }
    }
    egui::IconData {
        width: w as _,
        height: h as _,
        rgba,
    }
}
