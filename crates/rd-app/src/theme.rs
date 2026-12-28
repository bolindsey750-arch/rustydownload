use eframe::egui::{self, Color32, CornerRadius, FontFamily, FontId, Margin, Rect, Response, Sense, Stroke, StrokeKind, Ui, Vec2, pos2, vec2};

#[derive(Clone, Copy)]
pub struct Theme {
    pub dark: bool,
    pub window: Color32,
    pub panel: Color32,
    pub card: Color32,
    pub popup: Color32,
    pub field: Color32,
    pub hover: Color32,
    pub selected: Color32,
    pub border: Color32,
    pub text: Color32,
    pub muted: Color32,
    pub faint: Color32,
    pub accent: Color32,
    pub good: Color32,
    pub bad: Color32,
    pub warn: Color32,
}

impl Theme {
    pub fn new(dark: bool, accent: [u8; 3], glass: bool) -> Theme {
        let accent = Color32::from_rgb(accent[0], accent[1], accent[2]);
        let w = |a: u8| Color32::from_white_alpha(a);
        let b = |a: u8| Color32::from_black_alpha(a);
        if dark {
            Theme {
                dark,
                window: if glass { Color32::from_rgba_unmultiplied(18, 18, 20, 150) } else { Color32::from_rgb(22, 22, 25) },
                panel: if glass { Color32::from_rgba_unmultiplied(24, 24, 27, 190) } else { Color32::from_rgb(28, 28, 32) },
                card: w(9),
                popup: Color32::from_rgb(38, 38, 42),
                field: w(12),
                hover: w(14),
                selected: w(24),
                border: w(20),
                text: Color32::from_rgb(240, 240, 242),
                muted: Color32::from_rgb(160, 160, 168),
                faint: Color32::from_rgb(112, 112, 120),
                accent,
                good: Color32::from_rgb(88, 196, 128),
                bad: Color32::from_rgb(240, 104, 96),
                warn: Color32::from_rgb(236, 184, 72),
            }
        } else {
            Theme {
                dark,
                window: if glass { Color32::from_rgba_unmultiplied(236, 236, 240, 210) } else { Color32::from_rgb(236, 236, 240) },
                panel: if glass { Color32::from_rgba_unmultiplied(250, 250, 252, 235) } else { Color32::from_rgb(250, 250, 252) },
                card: b(6),
                popup: Color32::from_rgb(249, 249, 250),
                field: b(10),
                hover: b(12),
                selected: b(20),
                border: b(22),
                text: Color32::from_rgb(24, 24, 28),
                muted: Color32::from_rgb(96, 96, 104),
                faint: Color32::from_rgb(140, 140, 148),
                accent,
                good: Color32::from_rgb(30, 140, 76),
                bad: Color32::from_rgb(200, 50, 44),
                warn: Color32::from_rgb(170, 110, 0),
            }
        }
    }

    pub fn apply(&self, ctx: &egui::Context) {
        let mut v = if self.dark { egui::Visuals::dark() } else { egui::Visuals::light() };
        v.panel_fill = Color32::TRANSPARENT;
        v.window_fill = self.popup;
        v.window_stroke = Stroke::new(1.0_f32, self.border);
        v.window_corner_radius = CornerRadius::same(12);
        v.menu_corner_radius = CornerRadius::same(8);
        v.extreme_bg_color = self.field;
        v.faint_bg_color = self.card;
        v.override_text_color = Some(self.text);
        v.hyperlink_color = self.accent;
        v.selection.bg_fill = self.accent.gamma_multiply(0.45);
        v.selection.stroke = Stroke::new(1.0_f32, self.text);
        v.popup_shadow = egui::Shadow { offset: [0, 6], blur: 18, spread: 0, color: Color32::from_black_alpha(70) };
        v.window_shadow = egui::Shadow { offset: [0, 10], blur: 30, spread: 0, color: Color32::from_black_alpha(90) };
        let r = CornerRadius::same(6);
        for (wv, fill) in [
            (&mut v.widgets.noninteractive, Color32::TRANSPARENT),
            (&mut v.widgets.inactive, self.field),
            (&mut v.widgets.hovered, self.selected),
            (&mut v.widgets.active, self.selected),
            (&mut v.widgets.open, self.selected),
        ] {
            wv.bg_fill = fill;
            wv.weak_bg_fill = fill;
            wv.corner_radius = r;
            wv.bg_stroke = Stroke::new(1.0_f32, self.border);
            wv.fg_stroke = Stroke::new(1.0_f32, self.text);
            wv.expansion = 0.0;
        }
        v.widgets.inactive.bg_fill = if self.dark { Color32::from_gray(60) } else { Color32::from_gray(210) };
        v.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, self.faint);
        v.widgets.active.bg_stroke = Stroke::new(1.0_f32, self.accent);
        ctx.set_visuals(v);
        ctx.style_mut(|s| {
            s.spacing.item_spacing = vec2(8.0, 6.0);
            s.spacing.button_padding = vec2(10.0, 5.0);
            s.spacing.interact_size.y = 28.0;
            s.spacing.menu_margin = Margin::same(6);
            s.spacing.window_margin = Margin::same(16);
            s.spacing.scroll = egui::style::ScrollStyle::floating();
            s.interaction.tooltip_delay = 0.4;
            s.text_styles.insert(egui::TextStyle::Body, FontId::proportional(13.5));
            s.text_styles.insert(egui::TextStyle::Button, FontId::proportional(13.5));
            s.text_styles.insert(egui::TextStyle::Small, FontId::proportional(11.5));
            s.text_styles.insert(egui::TextStyle::Heading, FontId::new(20.0, strong()));
            s.text_styles.insert(egui::TextStyle::Monospace, FontId::monospace(12.5));
        });
    }
}

pub fn strong() -> FontFamily {
    FontFamily::Name("strong".into())
}

pub fn load_fonts(ctx: &egui::Context) {
    let mut f = egui::FontDefinitions::default();
    let read = |paths: &[&str]| paths.iter().find_map(|p| std::fs::read(p).ok());
    let win = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into());
    let wf = |n: &str| format!("{win}\\Fonts\\{n}");
    let regular = read(&[&wf("segoeui.ttf"), "/System/Library/Fonts/SFNS.ttf", "/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf", "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf"]);
    let bold = read(&[&wf("seguisb.ttf"), "/usr/share/fonts/truetype/noto/NotoSans-SemiBold.ttf", "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf"]);
    let mono = read(&[&wf("consola.ttf"), "/System/Library/Fonts/Menlo.ttc"]);
    let mut prop = f.families[&FontFamily::Proportional].clone();
    if let Some(b) = regular {
        f.font_data.insert("ui".into(), egui::FontData::from_owned(b).into());
        prop.insert(0, "ui".into());
    }
    // Fallbacks for scripts the UI font lacks.
    for (i, name) in ["msyh.ttc", "YuGothR.ttc", "malgun.ttf", "Nirmala.ttc", "Nirmala.ttf", "LeelawUI.ttf"].iter().enumerate() {
        if let Some(b) = read(&[&wf(name)]) {
            let key = format!("fb{i}");
            f.font_data.insert(key.clone(), egui::FontData::from_owned(b).into());
            prop.push(key);
        }
    }
    let mut st = prop.clone();
    if let Some(b) = bold {
        f.font_data.insert("ui-strong".into(), egui::FontData::from_owned(b).into());
        st.insert(0, "ui-strong".into());
    }
    if let Some(b) = mono {
        f.font_data.insert("mono".into(), egui::FontData::from_owned(b).into());
        f.families.get_mut(&FontFamily::Monospace).unwrap().insert(0, "mono".into());
    }
    f.families.insert(FontFamily::Proportional, prop);
    f.families.insert(strong(), st);
    ctx.set_fonts(f);
}

pub fn icon_image(name: &str, size: f32, color: Color32) -> egui::Image<'static> {
    let (n, svg) = crate::icon_data::ICONS.iter().find(|(n, _)| *n == name).copied().unwrap_or(crate::icon_data::ICONS[0]);
    egui::Image::from_bytes(format!("bytes://{n}.svg"), svg.as_bytes()).fit_to_exact_size(Vec2::splat(size)).tint(color)
}

pub fn paint_icon(ui: &Ui, name: &str, center: egui::Pos2, size: f32, color: Color32) {
    icon_image(name, size, color).paint_at(ui, Rect::from_center_size(center, Vec2::splat(size)));
}

pub fn icon(ui: &mut Ui, name: &str, size: f32, color: Color32) -> Response {
    let (r, resp) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    paint_icon(ui, name, r.center(), size, color);
    resp
}

pub fn icon_button(ui: &mut Ui, t: &Theme, name: &str, tip: &str, enabled: bool) -> Response {
    let (r, resp) = ui.allocate_exact_size(vec2(32.0, 30.0), if enabled { Sense::click() } else { Sense::hover() });
    if enabled && resp.hovered() {
        ui.painter().rect_filled(r, 6.0, if resp.is_pointer_button_down_on() { t.selected } else { t.hover });
    }
    paint_icon(ui, name, r.center(), 16.0, if enabled { t.text } else { t.faint.gamma_multiply(0.6) });
    if tip.is_empty() { resp } else { resp.on_hover_text(tip) }
}

pub fn text_button(ui: &mut Ui, t: &Theme, icon_name: Option<&str>, label: &str) -> Response {
    let galley = ui.painter().layout_no_wrap(label.into(), FontId::proportional(13.5), t.text);
    let iw = if icon_name.is_some() { 22.0 } else { 0.0 };
    let (r, resp) = ui.allocate_exact_size(vec2(galley.size().x + iw + 20.0, 30.0), Sense::click());
    if resp.hovered() {
        ui.painter().rect_filled(r, 6.0, t.hover);
    }
    if let Some(i) = icon_name {
        paint_icon(ui, i, pos2(r.left() + 17.0, r.center().y), 16.0, t.text);
    }
    ui.painter().galley(pos2(r.left() + 10.0 + iw, r.center().y - galley.size().y / 2.0), galley, t.text);
    resp
}

pub fn button(ui: &mut Ui, t: &Theme, label: &str) -> Response {
    ui.add(egui::Button::new(egui::RichText::new(label).color(t.text)).fill(t.field).stroke(Stroke::new(1.0_f32, t.border)).corner_radius(6).min_size(vec2(0.0, 30.0)))
}

pub fn primary(ui: &mut Ui, t: &Theme, label: &str) -> Response {
    ui.add(egui::Button::new(egui::RichText::new(label).color(Color32::WHITE).family(strong())).fill(t.accent).stroke(Stroke::NONE).corner_radius(6).min_size(vec2(88.0, 32.0)))
}

pub fn toggle(ui: &mut Ui, t: &Theme, on: &mut bool) -> Response {
    let (r, mut resp) = ui.allocate_exact_size(vec2(38.0, 20.0), Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    let a = ui.ctx().animate_bool_with_time(resp.id, *on, 0.12);
    let bg = if *on { t.accent } else { t.field };
    ui.painter().rect(r, 10.0, bg, Stroke::new(1.0_f32, if *on { t.accent } else { t.faint }), StrokeKind::Inside);
    let x = egui::lerp(r.left() + 10.0..=r.right() - 10.0, a);
    ui.painter().circle_filled(pos2(x, r.center().y), 6.0, if *on { Color32::WHITE } else { t.muted });
    resp
}

pub fn field(ui: &mut Ui, s: &mut String, hint: &str, width: f32) -> Response {
    ui.add(egui::TextEdit::singleline(s).hint_text(hint).desired_width(width).margin(Margin::symmetric(8, 6)))
}

pub fn bar(ui: &Ui, t: &Theme, r: Rect, frac: f32, color: Color32) {
    let rad = r.height() / 2.0;
    ui.painter().rect_filled(r, rad, t.selected);
    if frac > 0.0 {
        let w = (r.width() * frac.clamp(0.0, 1.0)).max(r.height());
        ui.painter().rect_filled(Rect::from_min_size(r.min, vec2(w, r.height())), rad, color);
    }
}

pub fn sparkline(ui: &Ui, r: Rect, data: &[f32], color: Color32) {
    if data.len() < 2 {
        return;
    }
    let max = data.iter().cloned().fold(1.0f32, f32::max);
    let step = r.width() / 119.0;
    let x0 = r.right() - step * (data.len() - 1) as f32;
    let pts: Vec<egui::Pos2> = data.iter().enumerate().map(|(i, v)| pos2(x0 + step * i as f32, r.bottom() - v / max * r.height())).collect();
    let mut mesh = egui::Mesh::default();
    let fill = color.gamma_multiply(0.18);
    for (i, p) in pts.iter().enumerate() {
        mesh.colored_vertex(*p, fill);
        mesh.colored_vertex(pos2(p.x, r.bottom()), Color32::TRANSPARENT);
        if i > 0 {
            let k = (i * 2) as u32;
            mesh.add_triangle(k - 2, k - 1, k);
            mesh.add_triangle(k - 1, k, k + 1);
        }
    }
    ui.painter().add(mesh);
    ui.painter().add(egui::Shape::line(pts, Stroke::new(1.5_f32, color)));
}

/// Draws one line of text clipped with an ellipsis to `width`.
pub fn text_at(ui: &Ui, pos: egui::Pos2, align: egui::Align2, text: &str, width: f32, font: FontId, color: Color32) {
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_string(), font, color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(width.max(1.0));
    let g = ui.painter().layout_job(job);
    let r = align.anchor_size(pos, g.size());
    ui.painter().galley(r.min, g, color);
}

pub fn card<R>(ui: &mut Ui, t: &Theme, add: impl FnOnce(&mut Ui) -> R) -> R {
    egui::Frame::new().fill(t.card).stroke(Stroke::new(1.0_f32, t.border)).corner_radius(8).inner_margin(Margin::symmetric(14, 10)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        add(ui)
    }).inner
}

pub fn setting_row(ui: &mut Ui, t: &Theme, icon_name: &str, title: &str, desc: &str, control: impl FnOnce(&mut Ui)) {
    card(ui, t, |ui| {
        ui.horizontal(|ui| {
            icon(ui, icon_name, 18.0, t.muted);
            ui.add_space(4.0);
            let w = (ui.available_width() * 0.55).max(160.0);
            ui.allocate_ui_with_layout(vec2(w, 0.0), egui::Layout::top_down(egui::Align::Min), |ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.label(egui::RichText::new(title).color(t.text));
                if !desc.is_empty() {
                    ui.label(egui::RichText::new(desc).size(12.0).color(t.muted));
                }
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), control);
        });
    });
}

pub fn section(ui: &mut Ui, t: &Theme, title: &str) {
    ui.add_space(10.0);
    ui.label(egui::RichText::new(title).family(strong()).color(t.text));
    ui.add_space(2.0);
}

pub fn muted(ui: &mut Ui, t: &Theme, s: impl Into<String>) {
    ui.label(egui::RichText::new(s).size(12.0).color(t.muted));
}
