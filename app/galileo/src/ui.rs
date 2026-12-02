//! Panels, menus and dialogs.

use eframe::egui::{self, Color32, RichText};
use galileo_core::coords::{CoordFormat, Units};
use galileo_kml::{
    AltitudeMode, Color, Feature, Geometry, IconStyle, LabelStyle, LineStyle, PolyStyle, Style,
    StyleSelector,
};
use galileo_tiles::{LayerKind, TerrainEncoding};

use crate::app::{GalileoApp, PropsDialog, kind_icon};
use crate::icons;
use crate::places::{FeatureRef, MY_PLACES, new_folder};
use crate::tools::{RulerMode, Tool, measure, measure_circle};

enum TreeAction {
    Select(FeatureRef),
    FlyTo(FeatureRef),
    SetVisible(FeatureRef, bool),
    Props(FeatureRef),
    EditOnGlobe(FeatureRef),
    Profile(FeatureRef),
    Delete(FeatureRef),
    SaveAs(FeatureRef),
    AddFolder(FeatureRef),
    Move(FeatureRef, isize),
    MoveInto(FeatureRef, FeatureRef),
    CloseLayer(u64),
    ToMyPlaces(FeatureRef),
}

fn c32(c: Color) -> Color32 {
    Color32::from_rgba_unmultiplied(c.r, c.g, c.b, c.a)
}

fn kml_color(c: Color32) -> Color {
    let [r, g, b, a] = c.to_srgba_unmultiplied();
    Color::rgba(r, g, b, a)
}

/// Very small HTML-to-text conversion for balloon descriptions.
pub fn html_to_text(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut tag = String::new();
    let mut in_tag = false;
    for ch in s.chars() {
        match ch {
            '<' => {
                in_tag = true;
                tag.clear();
            }
            '>' if in_tag => {
                in_tag = false;
                let t = tag.trim().to_ascii_lowercase();
                if t.starts_with("br")
                    || t.starts_with("/p")
                    || t.starts_with("/div")
                    || t.starts_with("/tr")
                    || t.starts_with("li")
                    || t.starts_with("/h")
                {
                    out.push('\n');
                } else if t.starts_with("/td") || t.starts_with("/th") {
                    out.push('\t');
                }
            }
            _ if in_tag => tag.push(ch),
            _ => out.push(ch),
        }
    }
    let out = out
        .replace("&nbsp;", " ")
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'");
    let mut lines: Vec<&str> = out.lines().map(str::trim).collect();
    lines.dedup_by(|a, b| a.is_empty() && b.is_empty());
    lines.join("\n").trim().to_string()
}

impl GalileoApp {
    pub fn top_bar(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        egui::Panel::top("menu").show(ui, |ui| {
            egui::MenuBar::new().ui(ui, |ui| {
                ui.menu_button("File", |ui| {
                    if ui.button("📂 Apri…  (Ctrl+O)").clicked() {
                        ui.close();
                        self.open_dialog(&ctx);
                    }
                    let recent = self.settings.recent_files.clone();
                    ui.add_enabled_ui(!recent.is_empty(), |ui| {
                        ui.menu_button("File recenti", |ui| {
                            for p in recent {
                                if ui.button(p.display().to_string()).clicked() {
                                    ui.close();
                                    self.open_file(&ctx, &p);
                                }
                            }
                        });
                    });
                    ui.separator();
                    if ui.button("💾 Salva I miei luoghi  (Ctrl+S)").clicked() {
                        ui.close();
                        self.save_my_places();
                        self.notify(&ctx, "I miei luoghi salvati", false);
                    }
                    let sel = self.selection.clone();
                    if ui
                        .add_enabled(
                            sel.is_some(),
                            egui::Button::new("Salva luogo come… (KMZ/KML)"),
                        )
                        .clicked()
                    {
                        ui.close();
                        if let Some(s) = sel {
                            self.save_feature_as(&ctx, &s);
                        }
                    }
                    if ui.button("📷 Salva immagine…  (Ctrl+Alt+S)").clicked() {
                        ui.close();
                        self.request_screenshot(&ctx);
                    }
                    ui.separator();
                    if ui.button("Esci").clicked() {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                });
                ui.menu_button("Modifica", |ui| {
                    self.add_menu(ui);
                    ui.separator();
                    let sel = self.selection.clone();
                    if ui
                        .add_enabled(sel.is_some(), egui::Button::new("Proprietà…"))
                        .clicked()
                    {
                        ui.close();
                        if let Some(s) = sel.clone() {
                            self.open_props(s);
                        }
                    }
                    if ui
                        .add_enabled(sel.is_some(), egui::Button::new("🗑 Elimina  (Canc)"))
                        .clicked()
                    {
                        ui.close();
                        self.confirm_delete = sel;
                    }
                });
                ui.menu_button("Visualizza", |ui| {
                    ui.checkbox(&mut self.settings.show_atmosphere, "Atmosfera");
                    ui.checkbox(&mut self.settings.show_grid, "Griglia lat/lon");
                    ui.checkbox(&mut self.settings.show_labels, "Etichette segnaposto");
                    ui.checkbox(&mut self.settings.show_debug, "Statistiche (F3)");
                    ui.separator();
                    let now = Self::now(&ctx);
                    if ui.button("Nord in alto  (N)").clicked() {
                        let mut c = self.nav.camera;
                        c.heading = 0.0;
                        self.nav.fly_to(c, now, 2.0);
                        ui.close();
                    }
                    if ui.button("Vista dall'alto  (U)").clicked() {
                        let mut c = self.nav.camera;
                        c.tilt = 0.0;
                        self.nav.fly_to(c, now, 2.0);
                        ui.close();
                    }
                    if ui.button("Globo intero  (R)").clicked() {
                        let mut c = self.nav.camera;
                        c.tilt = 0.0;
                        c.heading = 0.0;
                        c.range = 17_000_000.0;
                        self.nav.fly_to(c, now, 1.0);
                        ui.close();
                    }
                });
                ui.menu_button("Strumenti", |ui| {
                    if ui.button("📏 Righello  (Ctrl+Shift+R)").clicked() {
                        ui.close();
                        self.start_tool(Tool::Ruler {
                            mode: RulerMode::Line,
                            points: Vec::new(),
                        });
                    }
                    if ui.button("⚙ Impostazioni…").clicked() {
                        ui.close();
                        self.show_settings = true;
                    }
                });
                ui.menu_button("Aiuto", |ui| {
                    if ui.button("Scorciatoie e navigazione").clicked() {
                        ui.close();
                        self.show_shortcuts = true;
                    }
                    if ui.button("Informazioni su Galileo").clicked() {
                        ui.close();
                        self.show_about = true;
                    }
                });
            });
            ui.horizontal(|ui| {
                let t = |ui: &mut egui::Ui, text: &str, tip: &str, active: bool| {
                    ui.add(egui::Button::selectable(active, text))
                        .on_hover_text(tip)
                        .clicked()
                };
                if t(
                    ui,
                    "📌",
                    "Aggiungi segnaposto (Ctrl+Shift+P)",
                    self.tool == Tool::Placemark,
                ) {
                    self.start_tool(Tool::Placemark);
                }
                if t(
                    ui,
                    "〰",
                    "Aggiungi percorso (Ctrl+Shift+T)",
                    matches!(self.tool, Tool::Path(_)),
                ) {
                    self.start_tool(Tool::Path(Vec::new()));
                }
                if t(
                    ui,
                    "🔶",
                    "Aggiungi poligono (Ctrl+Shift+G)",
                    matches!(self.tool, Tool::Polygon(_)),
                ) {
                    self.start_tool(Tool::Polygon(Vec::new()));
                }
                if t(ui, "📁", "Aggiungi cartella", false) {
                    self.add_folder();
                }
                ui.separator();
                if t(
                    ui,
                    "📏",
                    "Righello (Ctrl+Shift+R)",
                    matches!(self.tool, Tool::Ruler { .. }),
                ) {
                    self.start_tool(Tool::Ruler {
                        mode: RulerMode::Line,
                        points: Vec::new(),
                    });
                }
                if t(ui, "🌐", "Griglia", self.settings.show_grid) {
                    self.settings.show_grid = !self.settings.show_grid;
                }
                if t(ui, "📷", "Salva immagine (Ctrl+Alt+S)", false) {
                    self.request_screenshot(&ctx);
                }
                if t(ui, "⚙", "Impostazioni", self.show_settings) {
                    self.show_settings = !self.show_settings;
                }
            });
        });
    }

    fn add_menu(&mut self, ui: &mut egui::Ui) {
        if ui.button("📌 Segnaposto  (Ctrl+Shift+P)").clicked() {
            ui.close();
            self.start_tool(Tool::Placemark);
        }
        if ui.button("〰 Percorso  (Ctrl+Shift+T)").clicked() {
            ui.close();
            self.start_tool(Tool::Path(Vec::new()));
        }
        if ui.button("🔶 Poligono  (Ctrl+Shift+G)").clicked() {
            ui.close();
            self.start_tool(Tool::Polygon(Vec::new()));
        }
        if ui.button("📁 Cartella").clicked() {
            ui.close();
            self.add_folder();
        }
    }

    fn add_folder(&mut self) {
        let target = self
            .selection
            .clone()
            .filter(|s| s.layer == MY_PLACES)
            .unwrap_or(FeatureRef::root(MY_PLACES));
        if let Some(r) = self
            .places
            .insert(&target, new_folder("Nuova cartella"), None)
        {
            self.selection = Some(r.clone());
            self.open_props(r);
        }
    }

    /// Open the properties with dragging on the globe already enabled.
    pub fn edit_on_globe(&mut self, r: FeatureRef) {
        self.open_props(r);
        if let Some(d) = &mut self.props {
            d.edit_vertices = true;
        }
    }

    pub fn open_props(&mut self, r: FeatureRef) {
        if let Some(f) = self.places.get(&r).cloned() {
            self.props = Some(PropsDialog {
                target: r,
                original: f,
                is_new: false,
                edit_vertices: false,
                icon_picker: false,
                icon_url: String::new(),
            });
        }
    }

    pub fn status_bar(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        egui::Panel::bottom("status").show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(self.status_text()).monospace());
                let (q, f) = self.globe.loader().pending();
                if q + f > 0 {
                    ui.add(egui::Spinner::new().size(12.0));
                    ui.label(RichText::new(format!("{} tile", q + f)).small());
                }
                if let Some(m) = &self.message
                    && Self::now(&ctx) < m.until
                {
                    let color = if m.error {
                        Color32::from_rgb(255, 120, 100)
                    } else {
                        Color32::from_rgb(140, 220, 140)
                    };
                    ui.separator();
                    ui.label(RichText::new(&m.text).color(color));
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(RichText::new(self.attribution()).small().weak());
                });
            });
        });
    }

    pub fn side_panel(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        egui::Panel::left("sidebar")
            .resizable(true)
            .default_size(310.0)
            .size_range(220.0..=520.0)
            .show(ui, |ui| {
                egui::ScrollArea::vertical()
                    .auto_shrink([true, false])
                    .show(ui, |ui| {
                        egui::CollapsingHeader::new(RichText::new("🔍 Cerca").strong())
                            .default_open(true)
                            .show(ui, |ui| {
                                self.search_ui(ui, &ctx);
                            });
                        egui::CollapsingHeader::new(RichText::new("📚 Luoghi").strong())
                            .default_open(true)
                            .show(ui, |ui| {
                                self.places_ui(ui, &ctx);
                            });
                        egui::CollapsingHeader::new(RichText::new("🗺 Livelli").strong())
                            .default_open(true)
                            .show(ui, |ui| {
                                self.layers_ui(ui);
                            });
                    });
            });
    }

    fn search_ui(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.horizontal(|ui| {
            let r = ui.add(
                egui::TextEdit::singleline(&mut self.search_text)
                    .hint_text("Luogo, indirizzo o lat, lon")
                    .desired_width(ui.available_width().min(460.0) - 40.0),
            );
            let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if ui.button("Vai").clicked() || enter {
                self.search(ctx);
            }
        });
        if self.search_rx.is_some() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Ricerca in corso…");
            });
        }
        let results = self.search_results.clone();
        let mut clear = false;
        for p in &results {
            ui.horizontal(|ui| {
                if ui.link(&p.name).on_hover_text(&p.category).clicked() {
                    self.fly_to_place(ctx, p);
                }
                if ui
                    .small_button("📌")
                    .on_hover_text("Aggiungi a I miei luoghi")
                    .clicked()
                {
                    let short = p.name.split(',').next().unwrap_or(&p.name).to_string();
                    let g = Geometry::Point(galileo_kml::Point {
                        coord: galileo_kml::Coord::new(p.lon, p.lat, 0.0),
                        ..Default::default()
                    });
                    self.create_feature(ctx, g, &short);
                }
            });
        }
        if !results.is_empty() && ui.small_button("Cancella risultati").clicked() {
            clear = true;
        }
        if clear {
            self.search_results.clear();
        }
    }

    fn places_ui(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let mut actions = Vec::new();
        for layer in &self.places.layers {
            let root = FeatureRef::root(layer.id);
            let title = if layer.id == MY_PLACES {
                "I miei luoghi".to_string()
            } else {
                let n = layer.name();
                format!(
                    "{}{}",
                    if n.is_empty() { "Senza nome" } else { n },
                    if layer.modified { " •" } else { "" }
                )
            };
            tree_node(
                ui,
                layer.root(),
                root,
                Some(&title),
                self.selection.as_ref(),
                &mut actions,
                layer.id == MY_PLACES,
            );
        }
        if self.places.layers.len() == 1 && self.places.my_places().root().children().is_empty() {
            ui.label(RichText::new("Apri un file KML/KMZ (Ctrl+O o trascinalo sulla finestra) oppure crea un segnaposto.").weak().small());
        }
        for a in actions {
            match a {
                TreeAction::Select(r) => {
                    self.selection = Some(r);
                }
                TreeAction::FlyTo(r) => {
                    self.selection = Some(r.clone());
                    self.fly_to_feature(ctx, &r);
                    if matches!(self.places.get(&r), Some(Feature::Placemark(_))) {
                        self.balloon = Some(r);
                    }
                }
                TreeAction::SetVisible(r, v) => {
                    if let Some(f) = self.places.get_mut(&r) {
                        f.common_mut().visibility = v;
                    }
                    if r.layer == MY_PLACES {
                        self.schedule_save(ctx);
                    }
                }
                TreeAction::Props(r) => self.open_props(r),
                TreeAction::EditOnGlobe(r) => self.edit_on_globe(r),
                TreeAction::Profile(r) => self.profile_of_feature(&r),
                TreeAction::Delete(r) => self.confirm_delete = Some(r),
                TreeAction::SaveAs(r) => self.save_feature_as(ctx, &r),
                TreeAction::AddFolder(r) => {
                    if let Some(n) = self.places.insert(&r, new_folder("Nuova cartella"), None) {
                        self.selection = Some(n.clone());
                        self.open_props(n);
                    }
                }
                TreeAction::Move(r, d) => {
                    if let Some(n) = self.places.swap_with_sibling(&r, d) {
                        self.selection = Some(n);
                        self.schedule_save(ctx);
                    }
                }
                TreeAction::MoveInto(from, to) => self.pending_move = Some((from, to)),
                TreeAction::CloseLayer(id) => self.close_layer(id),
                TreeAction::ToMyPlaces(r) => {
                    self.pending_move = Some((r, FeatureRef::root(MY_PLACES)))
                }
            }
        }
    }

    fn layers_ui(&mut self, ui: &mut egui::Ui) {
        let mut changed = false;
        ui.label(RichText::new("Immagini di base").small().weak());
        let imagery: Vec<(String, String, bool)> = self
            .settings
            .sources_of(LayerKind::Imagery)
            .map(|s| (s.id.clone(), s.name.clone(), s.usable()))
            .collect();
        for (id, name, usable) in imagery {
            let r = ui.add_enabled(
                usable,
                egui::RadioButton::new(self.settings.imagery_id == id, name),
            );
            let r = if usable {
                r
            } else {
                r.on_disabled_hover_text("Imposta la chiave API in Impostazioni")
            };
            if r.clicked() {
                self.settings.imagery_id = id;
                changed = true;
            }
        }
        ui.add_space(4.0);
        ui.label(RichText::new("Sovrapposizioni").small().weak());
        let overlays: Vec<(String, String)> = self
            .settings
            .sources_of(LayerKind::Overlay)
            .map(|s| (s.id.clone(), s.name.clone()))
            .collect();
        for (id, name) in overlays {
            let mut on = self.settings.overlay_ids.contains(&id);
            if ui.checkbox(&mut on, name).changed() {
                if on {
                    self.settings.overlay_ids.push(id);
                } else {
                    self.settings.overlay_ids.retain(|o| o != &id);
                }
                changed = true;
            }
        }
        ui.add_space(4.0);
        let mut terrain_on = self.settings.terrain_id.is_some();
        if ui.checkbox(&mut terrain_on, "Terreno 3D").changed() {
            self.settings.terrain_id = terrain_on.then(|| {
                self.settings
                    .sources_of(LayerKind::Terrain)
                    .find(|s| s.usable())
                    .map(|s| s.id.clone())
                    .unwrap_or_default()
            });
            changed = true;
        }
        ui.checkbox(&mut self.settings.show_atmosphere, "Atmosfera");
        ui.checkbox(&mut self.settings.show_labels, "Etichette segnaposto");
        ui.checkbox(&mut self.settings.show_grid, "Griglia");
        if changed {
            self.apply_settings();
        }
    }

    pub fn windows(&mut self, ctx: &egui::Context) {
        self.tool_window(ctx);
        self.props_window(ctx);
        self.balloon_window(ctx);
        self.settings_window(ctx);
        self.delete_window(ctx);
        let mut about = self.show_about;
        egui::Window::new("Informazioni su Galileo")
            .open(&mut about)
            .collapsible(false)
            .resizable(false)
            .show(ctx, |ui| {
                ui.heading(format!("Galileo {}", env!("CARGO_PKG_VERSION")));
                ui.label("Globo virtuale ad alte prestazioni scritto in Rust (wgpu + egui).");
                ui.label("Importa ed esporta KML/KMZ, terreno 3D, ricerca, misure.");
                ui.separator();
                ui.label(RichText::new("Dati mappa").strong());
                ui.label(self.attribution());
                ui.label("Ricerca: © OpenStreetMap contributors (Nominatim)");
                ui.separator();
                ui.label("© 2026 th3f3n1x87 · Software libero, licenza GNU GPL v3 o successiva.");
                ui.hyperlink_to(
                    "github.com/th3f3n1x87/galileo",
                    env!("CARGO_PKG_REPOSITORY"),
                );
            });
        self.show_about = about;
        let mut sc = self.show_shortcuts;
        egui::Window::new("Scorciatoie e navigazione")
            .open(&mut sc)
            .collapsible(false)
            .show(ctx, |ui| {
                egui::Grid::new("shortcuts").striped(true).show(ui, |ui| {
                    for (k, v) in [
                        ("Trascina (sinistro)", "Sposta il globo"),
                        ("Rotella / trascina (destro)", "Zoom (verso il cursore)"),
                        ("Trascina (centrale) o Shift+sinistro", "Ruota e inclina"),
                        ("Doppio clic sinistro / destro", "Zoom avanti / indietro"),
                        ("Frecce", "Sposta"),
                        ("Shift + frecce", "Ruota / inclina"),
                        ("PagSu / PagGiù, + / −", "Zoom"),
                        ("N", "Nord in alto"),
                        ("U", "Vista dall'alto"),
                        ("R", "Globo intero"),
                        ("Ctrl+O", "Apri KML/KMZ"),
                        ("Ctrl+S", "Salva I miei luoghi"),
                        ("Ctrl+Shift+P / T / G", "Segnaposto / percorso / poligono"),
                        ("Ctrl+Shift+R", "Righello"),
                        ("Invio / doppio clic", "Termina disegno"),
                        ("Backspace", "Rimuovi ultimo punto"),
                        ("Esc", "Annulla strumento / deseleziona"),
                        ("Canc", "Elimina selezione"),
                        ("Ctrl+Alt+S", "Salva immagine"),
                        ("F3", "Statistiche"),
                    ] {
                        ui.label(RichText::new(k).monospace());
                        ui.label(v);
                        ui.end_row();
                    }
                });
            });
        self.show_shortcuts = sc;
    }

    fn tool_window(&mut self, ctx: &egui::Context) {
        if !self.tool.is_active() || self.tool == Tool::Placemark && self.props.is_some() {
            return;
        }
        let mut open = true;
        let mut finish = false;
        let mut profile: Option<Vec<galileo_kml::Coord>> = None;
        let cursor = self.cursor.map(|c| c.0);
        egui::Window::new(self.tool.title())
            .open(&mut open)
            .anchor(egui::Align2::RIGHT_BOTTOM, [-12.0, -12.0])
            .resizable(false)
            .collapsible(false)
            .show(ctx, |ui| {
                if let Tool::Ruler { mode, points } = &mut self.tool {
                    ui.horizontal(|ui| {
                        for (m, label) in [
                            (RulerMode::Line, "Linea"),
                            (RulerMode::Path, "Percorso"),
                            (RulerMode::Polygon, "Poligono"),
                            (RulerMode::Circle, "Cerchio"),
                        ] {
                            if ui.selectable_label(*mode == m, label).clicked() {
                                *mode = m;
                                points.clear();
                            }
                        }
                    });
                }
                let closed = self.tool.closed();
                let pts = self.tool.points().to_vec();
                match &self.tool {
                    Tool::Placemark => {
                        ui.label("Fai clic sul globo per posizionare il segnaposto.");
                    }
                    _ => {
                        let circle = self.tool.is_circle();
                        ui.label(match (circle, pts.len()) {
                            (true, 0) => "Fai clic sul centro del cerchio.",
                            (true, 1) => "Fai clic per fissare il raggio.",
                            (true, _) => "Fai clic per un nuovo cerchio.",
                            (false, 0) => "Fai clic sul globo per aggiungere punti.",
                            _ => "Clic: aggiungi · Backspace: annulla · Invio/doppio clic: termina",
                        });
                        let live = if matches!(
                            self.tool,
                            Tool::Ruler {
                                mode: RulerMode::Line,
                                ..
                            }
                        ) && pts.len() >= 2
                        {
                            None
                        } else {
                            cursor
                        };
                        let rows = if circle {
                            match (pts.first(), pts.get(1).copied().or(cursor)) {
                                (Some(&c), Some(e)) => measure_circle(c, e, self.settings.units),
                                _ => Vec::new(),
                            }
                        } else {
                            measure(
                                &pts,
                                live.filter(|_| !pts.is_empty()),
                                closed,
                                self.settings.units,
                            )
                        };
                        egui::Grid::new("measure").show(ui, |ui| {
                            for (k, v) in rows {
                                ui.label(k);
                                ui.label(RichText::new(v).strong().monospace());
                                ui.end_row();
                            }
                        });
                        ui.horizontal(|ui| {
                            ui.radio_value(&mut self.settings.units, Units::Metric, "Metrico");
                            ui.radio_value(&mut self.settings.units, Units::Imperial, "Imperiale");
                        });
                    }
                }
                ui.horizontal(|ui| {
                    match &self.tool {
                        Tool::Path(_) | Tool::Polygon(_) => {
                            if ui.button("✔ Termina").clicked() {
                                finish = true;
                            }
                        }
                        Tool::Ruler { mode, points }
                            if matches!(mode, RulerMode::Line | RulerMode::Path)
                                && points.len() >= 2
                                && ui.button("📈 Profilo").clicked() =>
                        {
                            let coords = points
                                .iter()
                                .map(|p| galileo_kml::Coord::new(p.lon, p.lat, 0.0))
                                .collect();
                            profile = Some(coords);
                        }
                        _ => {}
                    }
                    match &self.tool {
                        Tool::Ruler { mode, points }
                            if *mode != RulerMode::Line
                                && points.len() >= 2
                                && ui.button("Salva come luogo").clicked() =>
                        {
                            let m = *mode;
                            let p = points.clone();
                            self.tool = match m {
                                RulerMode::Polygon => Tool::Polygon(p),
                                RulerMode::Circle => {
                                    let mut ring = self.tool.outline(None);
                                    ring.pop();
                                    Tool::Polygon(ring)
                                }
                                _ => Tool::Path(p),
                            };
                            finish = true;
                        }
                        _ => {}
                    }
                    if let Some(p) = self.tool.points_mut()
                        && !p.is_empty()
                        && ui.button("Ricomincia").clicked()
                    {
                        p.clear();
                    }
                });
            });
        if let Some(coords) = profile {
            self.show_profile(
                "Righello".into(),
                coords,
                galileo_kml::AltitudeMode::ClampToGround,
            );
        }
        if finish {
            self.finish_tool(ctx);
        }
        if !open {
            self.tool = Tool::None;
        }
    }

    fn props_window(&mut self, ctx: &egui::Context) {
        let Some(dlg) = &self.props else { return };
        let target = dlg.target.clone();
        let Some(mut f) = self.places.get(&target).cloned() else {
            self.props = None;
            return;
        };
        let is_new = dlg.is_new;
        let mut edit_vertices = dlg.edit_vertices;
        let mut icon_picker = dlg.icon_picker;
        let mut icon_url = dlg.icon_url.clone();
        let mut changed = false;
        let mut close: Option<bool> = None; // Some(true) = OK, Some(false) = Cancel
        let mut style_changed = false;
        let layer_styles = self
            .places
            .layer(target.layer)
            .map(|l| l.styles.clone())
            .unwrap_or_default();
        let mut rs = layer_styles.resolve(f.common(), false);
        let is_point = matches!(
            &f,
            Feature::Placemark(galileo_kml::Placemark {
                geometry: Some(Geometry::Point(_)),
                ..
            })
        );
        // Textures are fetched up front: the window closure cannot borrow `self` mutably.
        let current_icon = rs
            .icon_href
            .clone()
            .filter(|_| is_point)
            .and_then(|h| self.icon_texture(ctx, target.layer, &h));
        let palette: Vec<PaletteGroup> = if is_point && icon_picker {
            icons::PALETTE
                .iter()
                .map(|(group, names)| {
                    let items = names
                        .iter()
                        .map(|n| {
                            let u = icons::url(n);
                            let t = self.icon_texture(ctx, target.layer, &u);
                            (u, t)
                        })
                        .collect();
                    (*group, items)
                })
                .collect()
        } else {
            Vec::new()
        };
        let icons_dir = self.paths.icons_dir();
        let mut new_icon: Option<Option<String>> = None;
        let mut want_profile = false;
        let mut icon_error: Option<String> = None;
        let fmt = self.settings.coord_format;
        let snapshot = self.current_lookat();
        egui::Window::new(format!("Proprietà – {}", f.kind_name()))
            .collapsible(false)
            .default_width(380.0)
            .show(ctx, |ui| {
                egui::Grid::new("props").num_columns(2).show(ui, |ui| {
                    ui.label("Nome");
                    changed |= ui.text_edit_singleline(&mut f.common_mut().name).changed();
                    ui.end_row();
                });
                if let Feature::Placemark(p) = &mut f {
                    match &mut p.geometry {
                        Some(Geometry::Point(pt)) => {
                            egui::Grid::new("point").num_columns(2).show(ui, |ui| {
                                ui.label("Latitudine");
                                changed |= ui
                                    .add(
                                        egui::DragValue::new(&mut pt.coord.lat)
                                            .speed(0.0001)
                                            .range(-90.0..=90.0)
                                            .max_decimals(7),
                                    )
                                    .changed();
                                ui.end_row();
                                ui.label("Longitudine");
                                changed |= ui
                                    .add(
                                        egui::DragValue::new(&mut pt.coord.lon)
                                            .speed(0.0001)
                                            .range(-180.0..=180.0)
                                            .max_decimals(7),
                                    )
                                    .changed();
                                ui.end_row();
                                ui.label("");
                                ui.label(
                                    RichText::new(galileo_core::coords::format_latlon(
                                        galileo_core::LatLon::new(pt.coord.lat, pt.coord.lon),
                                        fmt,
                                    ))
                                    .small()
                                    .weak(),
                                );
                                ui.end_row();
                                ui.label("Altitudine (m)");
                                changed |= ui
                                    .add(egui::DragValue::new(&mut pt.coord.alt).speed(1.0))
                                    .changed();
                                ui.end_row();
                                ui.label("Modalità");
                                changed |= altitude_combo(ui, "pt-alt", &mut pt.altitude_mode);
                                ui.end_row();
                                ui.label("");
                                changed |= ui
                                    .checkbox(&mut pt.extrude, "Estendi fino al suolo")
                                    .changed();
                                ui.end_row();
                            });
                            ui.checkbox(
                                &mut edit_vertices,
                                "✏ Sposta con il mouse (trascina il segnaposto sul globo)",
                            );
                        }
                        Some(Geometry::LineString(l)) => {
                            ui.horizontal(|ui| {
                                ui.label(format!("{} vertici", l.coords.len()));
                                changed |= altitude_combo(ui, "l-alt", &mut l.altitude_mode);
                                changed |=
                                    ui.checkbox(&mut l.extrude, "Estendi al suolo").changed();
                            });
                            ui.horizontal(|ui| {
                                ui.checkbox(
                                    &mut edit_vertices,
                                    "✏ Modifica vertici sul globo (trascina i quadratini)",
                                );
                                if ui.button("📈 Profilo altimetrico").clicked() {
                                    want_profile = true;
                                }
                            });
                        }
                        Some(Geometry::Polygon(pg)) => {
                            ui.horizontal(|ui| {
                                ui.label(format!(
                                    "{} vertici, {} fori",
                                    pg.outer.len().saturating_sub(1),
                                    pg.inner.len()
                                ));
                                changed |= altitude_combo(ui, "p-alt", &mut pg.altitude_mode);
                                changed |= ui.checkbox(&mut pg.extrude, "Estrudi").changed();
                            });
                            ui.checkbox(
                                &mut edit_vertices,
                                "✏ Modifica vertici sul globo (trascina i quadratini)",
                            );
                        }
                        _ => {}
                    }
                    // Measurements
                    if let Some(g) = &p.geometry {
                        let mut pts = Vec::new();
                        let closed = matches!(g, Geometry::Polygon(_));
                        match g {
                            Geometry::LineString(l) => {
                                pts = l
                                    .coords
                                    .iter()
                                    .map(|c| galileo_core::LatLon::new(c.lat, c.lon))
                                    .collect()
                            }
                            Geometry::Polygon(pg) => {
                                pts = pg
                                    .outer
                                    .iter()
                                    .map(|c| galileo_core::LatLon::new(c.lat, c.lon))
                                    .collect()
                            }
                            _ => {}
                        }
                        if pts.len() >= 2 {
                            let m = measure(&pts, None, closed, self.settings.units);
                            ui.horizontal_wrapped(|ui| {
                                for (k, v) in m {
                                    ui.label(format!("{k}: {v}"));
                                }
                            });
                        }
                    }
                }
                ui.separator();
                ui.label("Descrizione");
                let mut desc = f.common().description.clone().unwrap_or_default();
                if ui
                    .add(
                        egui::TextEdit::multiline(&mut desc)
                            .desired_rows(4)
                            .desired_width(f32::INFINITY),
                    )
                    .changed()
                {
                    f.common_mut().description = (!desc.is_empty()).then_some(desc);
                    changed = true;
                }
                if let Feature::Placemark(p) = &f {
                    ui.separator();
                    ui.label(RichText::new("Stile").strong());
                    let kind = p.geometry.as_ref().map(|g| g.kind_name()).unwrap_or("");
                    egui::Grid::new("style").num_columns(2).show(ui, |ui| {
                        if kind == "Point" {
                            ui.label("Icona");
                            ui.horizontal(|ui| {
                                match current_icon {
                                    Some(t) => {
                                        ui.add(egui::Image::new((t, egui::vec2(28.0, 28.0))));
                                    }
                                    None => {
                                        let (r, _) = ui.allocate_exact_size(
                                            egui::vec2(28.0, 28.0),
                                            egui::Sense::hover(),
                                        );
                                        let c = rs.icon_color;
                                        crate::app::draw_pin(
                                            ui.painter(),
                                            r.center_bottom(),
                                            20.0,
                                            Color32::from_rgba_unmultiplied(c.r, c.g, c.b, c.a),
                                        );
                                    }
                                }
                                ui.toggle_value(&mut icon_picker, "Cambia icona…");
                            });
                            ui.end_row();
                            style_changed |= color_row(ui, "Colore icona", &mut rs.icon_color);
                            ui.label("Scala icona");
                            style_changed |= ui
                                .add(egui::Slider::new(&mut rs.icon_scale, 0.0..=4.0))
                                .changed();
                            ui.end_row();
                            style_changed |= color_row(ui, "Colore etichetta", &mut rs.label_color);
                            ui.label("Scala etichetta");
                            style_changed |= ui
                                .add(egui::Slider::new(&mut rs.label_scale, 0.0..=4.0))
                                .changed();
                            ui.end_row();
                        } else {
                            style_changed |= color_row(ui, "Colore linea", &mut rs.line_color);
                            style_changed |= opacity_row(ui, "Opacità linea", &mut rs.line_color);
                            ui.label("Spessore linea");
                            style_changed |= ui
                                .add(egui::Slider::new(&mut rs.line_width, 0.0..=20.0))
                                .changed();
                            ui.end_row();
                            if kind == "Polygon" || kind == "MultiGeometry" {
                                style_changed |= color_row(ui, "Colore area", &mut rs.poly_color);
                                style_changed |=
                                    opacity_row(ui, "Opacità area", &mut rs.poly_color);
                                ui.label("");
                                ui.horizontal(|ui| {
                                    style_changed |= ui.checkbox(&mut rs.fill, "Riempi").changed();
                                    style_changed |=
                                        ui.checkbox(&mut rs.outline, "Contorno").changed();
                                });
                                ui.end_row();
                            }
                        }
                    });
                    if is_point && icon_picker {
                        icon_picker_ui(
                            ui,
                            &palette,
                            rs.icon_href.as_deref(),
                            &mut icon_url,
                            &icons_dir,
                            &mut new_icon,
                            &mut icon_error,
                        );
                    }
                }
                ui.separator();
                ui.horizontal(|ui| {
                    if ui
                        .button("📷 Usa vista attuale")
                        .on_hover_text("Salva la vista corrente (LookAt) nel luogo")
                        .clicked()
                    {
                        f.common_mut().view = Some(snapshot.clone());
                        changed = true;
                    }
                    if f.common().view.is_some() && ui.button("Rimuovi vista").clicked() {
                        f.common_mut().view = None;
                        changed = true;
                    }
                });
                ui.separator();
                ui.horizontal(|ui| {
                    if ui.button("OK").clicked() {
                        close = Some(true);
                    }
                    if ui.button("Annulla").clicked() {
                        close = Some(false);
                    }
                });
            });
        if let Some(h) = new_icon {
            // Standard icons are colored already: show them as in the picker.
            if h.as_deref().is_some_and(|h| h.starts_with("http")) {
                rs.icon_color = galileo_kml::Color::WHITE;
            }
            rs.icon_href = h;
            style_changed = true;
        }
        if let Some(e) = icon_error {
            self.notify(ctx, e, true);
        }
        if want_profile {
            self.profile_of_feature(&target);
        }
        if style_changed {
            let old_icon = f.common().styles.iter().find_map(|s| match s {
                StyleSelector::Style(st) => st.icon.clone(),
                _ => None,
            });
            let icon_extra = match &old_icon {
                Some(o) if o.href == rs.icon_href => o.extra.clone(),
                Some(o) => icons::icon_extra(&o.extra, rs.icon_href.as_deref()),
                None => icons::icon_extra(&[], rs.icon_href.as_deref()),
            };
            let st = Style {
                id: None,
                icon: Some(IconStyle {
                    color: Some(rs.icon_color),
                    scale: Some(rs.icon_scale),
                    heading: (rs.icon_heading != 0.0).then_some(rs.icon_heading),
                    href: rs.icon_href.clone(),
                    extra: icon_extra,
                }),
                label: Some(LabelStyle {
                    color: Some(rs.label_color),
                    scale: Some(rs.label_scale),
                }),
                line: Some(LineStyle {
                    color: Some(rs.line_color),
                    width: Some(rs.line_width),
                }),
                poly: Some(PolyStyle {
                    color: Some(rs.poly_color),
                    fill: Some(rs.fill),
                    outline: Some(rs.outline),
                }),
                extra: Vec::new(),
            };
            let c = f.common_mut();
            c.styles.retain(|s| !matches!(s, StyleSelector::Style(_)));
            c.styles.push(StyleSelector::Style(st));
            changed = true;
        }
        if changed && let Some(dst) = self.places.get_mut(&target) {
            *dst = f;
            self.places.refresh_styles(target.layer);
        }
        if let Some(d) = &mut self.props {
            d.edit_vertices = edit_vertices;
            d.icon_picker = icon_picker;
            d.icon_url = icon_url;
        }
        match close {
            Some(true) => {
                self.props = None;
                if target.layer == MY_PLACES {
                    self.schedule_save(ctx);
                }
            }
            Some(false) => {
                let original = self.props.take().map(|p| p.original);
                if is_new {
                    self.places.remove(&target);
                    self.selection = None;
                } else if let (Some(o), Some(dst)) = (original, self.places.get_mut(&target)) {
                    *dst = o;
                    self.places.refresh_styles(target.layer);
                }
            }
            None => {}
        }
    }

    fn balloon_window(&mut self, ctx: &egui::Context) {
        let Some(r) = self.balloon.clone() else {
            return;
        };
        let Some(f) = self.places.get(&r).cloned() else {
            self.balloon = None;
            return;
        };
        let mut open = true;
        let mut action = None;
        egui::Window::new(if f.name().is_empty() {
            "Luogo"
        } else {
            f.name()
        })
        .id(egui::Id::unique("balloon"))
        .open(&mut open)
        .default_width(320.0)
        .anchor(egui::Align2::RIGHT_TOP, [-90.0, 60.0])
        .show(ctx, |ui| {
            egui::ScrollArea::vertical()
                .max_height(320.0)
                .show(ui, |ui| {
                    if let Some(s) = &f.common().snippet {
                        ui.label(RichText::new(s).italics());
                    }
                    if let Some(d) = &f.common().description {
                        ui.label(html_to_text(d));
                    }
                    if let Some(x) = &f.common().extended_data
                        && !x.data.is_empty()
                    {
                        ui.separator();
                        egui::Grid::new("ext").striped(true).show(ui, |ui| {
                            for d in &x.data {
                                ui.label(
                                    RichText::new(d.display_name.as_deref().unwrap_or(&d.name))
                                        .strong(),
                                );
                                ui.label(&d.value);
                                ui.end_row();
                            }
                        });
                    }
                    if let Feature::Placemark(p) = &f
                        && let Some(Geometry::Point(pt)) = &p.geometry
                    {
                        ui.separator();
                        ui.label(
                            RichText::new(galileo_core::coords::format_latlon(
                                galileo_core::LatLon::new(pt.coord.lat, pt.coord.lon),
                                self.settings.coord_format,
                            ))
                            .monospace()
                            .small(),
                        );
                    }
                });
            ui.separator();
            ui.horizontal(|ui| {
                if ui.button("🎯 Vola").clicked() {
                    action = Some(0);
                }
                if ui.button("Proprietà").clicked() {
                    action = Some(1);
                }
                if editable_on_globe(&f) && ui.button("✏ Modifica").clicked() {
                    action = Some(3);
                }
                if has_line(&f) && ui.button("📈 Profilo").clicked() {
                    action = Some(4);
                }
                if ui.button("Salva come…").clicked() {
                    action = Some(2);
                }
            });
        });
        match action {
            Some(0) => self.fly_to_feature(ctx, &r),
            Some(1) => self.open_props(r.clone()),
            Some(2) => self.save_feature_as(ctx, &r),
            Some(3) => self.edit_on_globe(r.clone()),
            Some(4) => self.profile_of_feature(&r),
            _ => {}
        }
        if !open {
            self.balloon = None;
        }
    }

    fn delete_window(&mut self, ctx: &egui::Context) {
        let Some(r) = self.confirm_delete.clone() else {
            return;
        };
        let name = self
            .places
            .get(&r)
            .map(|f| f.name().to_string())
            .unwrap_or_default();
        let mut decision = None;
        egui::Window::new("Conferma")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                if r.path.is_empty() {
                    ui.label(format!(
                        "Chiudere il livello «{name}»? Le modifiche non salvate andranno perse."
                    ));
                } else {
                    ui.label(format!("Eliminare «{name}»?"));
                }
                ui.horizontal(|ui| {
                    if ui.button("Elimina").clicked() {
                        decision = Some(true);
                    }
                    if ui.button("Annulla").clicked() {
                        decision = Some(false);
                    }
                });
            });
        match decision {
            Some(true) => {
                self.confirm_delete = None;
                self.delete_feature(&r);
                if r.layer == MY_PLACES {
                    self.schedule_save(ctx);
                }
            }
            Some(false) => self.confirm_delete = None,
            None => {}
        }
    }

    fn settings_window(&mut self, ctx: &egui::Context) {
        let mut open = self.show_settings;
        let mut changed = false;
        egui::Window::new("Impostazioni").open(&mut open).default_width(520.0).show(ctx, |ui| {
            egui::CollapsingHeader::new("Generale").default_open(true).show(ui, |ui| {
                egui::Grid::new("gen").num_columns(2).show(ui, |ui| {
                    ui.label("Unità");
                    ui.horizontal(|ui| {
                        ui.radio_value(&mut self.settings.units, Units::Metric, "Metriche");
                        ui.radio_value(&mut self.settings.units, Units::Imperial, "Imperiali");
                    });
                    ui.end_row();
                    ui.label("Coordinate");
                    ui.horizontal(|ui| {
                        ui.radio_value(&mut self.settings.coord_format, CoordFormat::Decimal, "Gradi decimali");
                        ui.radio_value(&mut self.settings.coord_format, CoordFormat::Dms, "GMS");
                        ui.radio_value(&mut self.settings.coord_format, CoordFormat::DecimalMinutes, "Gradi, minuti dec.");
                    });
                    ui.end_row();
                    ui.label("Velocità volo");
                    ui.add(egui::Slider::new(&mut self.settings.fly_speed, 0.2..=4.0));
                    ui.end_row();
                    ui.label("Velocità zoom");
                    ui.add(egui::Slider::new(&mut self.settings.mouse_zoom_speed, 0.2..=4.0));
                    ui.end_row();
                    ui.label("Qualità dettaglio");
                    changed |= ui
                        .add(egui::Slider::new(&mut self.settings.lod_threshold, 0.5..=3.0).text("(basso = più nitido)"))
                        .changed();
                    ui.end_row();
                    ui.label("Esagerazione terreno");
                    changed |= ui.add(egui::Slider::new(&mut self.settings.terrain_exaggeration, 0.5..=5.0)).changed();
                    ui.end_row();
                });
            });
            egui::CollapsingHeader::new("Sorgenti mappa e chiavi API").default_open(true).show(ui, |ui| {
                let terrain: Vec<(String, String, bool)> =
                    self.settings.sources_of(LayerKind::Terrain).map(|s| (s.id.clone(), s.name.clone(), s.usable())).collect();
                ui.horizontal(|ui| {
                    ui.label("Terreno:");
                    let current = self.settings.terrain_id.clone();
                    let label = current
                        .as_deref()
                        .and_then(|id| self.settings.source(id))
                        .map(|s| s.name.clone())
                        .unwrap_or_else(|| "Nessuno".into());
                    egui::ComboBox::from_id_salt("terrain").selected_text(label).show_ui(ui, |ui| {
                        if ui.selectable_label(current.is_none(), "Nessuno").clicked() {
                            self.settings.terrain_id = None;
                            changed = true;
                        }
                        for (id, name, usable) in terrain {
                            if ui.add_enabled(usable, egui::Button::selectable(current.as_deref() == Some(&id), name)).clicked() {
                                self.settings.terrain_id = Some(id);
                                changed = true;
                            }
                        }
                    });
                });
                ui.separator();
                let mut remove = None;
                egui::Grid::new("sources").striped(true).num_columns(4).show(ui, |ui| {
                    ui.label(RichText::new("Sorgente").strong());
                    ui.label(RichText::new("Tipo").strong());
                    ui.label(RichText::new("Chiave API").strong());
                    ui.label("");
                    ui.end_row();
                    for (i, s) in self.settings.sources.iter_mut().enumerate() {
                        ui.label(&s.name).on_hover_text(&s.url);
                        ui.label(match s.kind {
                            LayerKind::Imagery => "Immagini",
                            LayerKind::Overlay => "Sovrapposizione",
                            LayerKind::Terrain => "Terreno",
                        });
                        if s.requires_key || s.url.contains("{key}") {
                            changed |= ui.add(egui::TextEdit::singleline(&mut s.api_key).password(true).desired_width(160.0)).changed();
                        } else {
                            ui.label(RichText::new("non richiesta").weak());
                        }
                        if !s.builtin {
                            if ui.small_button("🗑").clicked() {
                                remove = Some(i);
                            }
                        } else {
                            ui.label("");
                        }
                        ui.end_row();
                    }
                });
                if let Some(i) = remove {
                    self.settings.sources.remove(i);
                    changed = true;
                }
                ui.separator();
                ui.label(RichText::new("Aggiungi sorgente XYZ / WMTS").strong());
                ui.label(RichText::new("Segnaposto URL: {z} {x} {y} {-y} {s} {key} {quadkey} {TileMatrix} {TileCol} {TileRow}").small().weak());
                let ns = &mut self.new_source;
                egui::Grid::new("newsrc").num_columns(2).show(ui, |ui| {
                    ui.label("Nome");
                    ui.text_edit_singleline(&mut ns.name);
                    ui.end_row();
                    ui.label("URL");
                    ui.add(egui::TextEdit::singleline(&mut ns.url).desired_width(360.0).hint_text("https://…/{z}/{x}/{y}.png"));
                    ui.end_row();
                    ui.label("Tipo");
                    ui.horizontal(|ui| {
                        ui.radio_value(&mut ns.kind, LayerKind::Imagery, "Immagini");
                        ui.radio_value(&mut ns.kind, LayerKind::Overlay, "Sovrapposizione");
                        ui.radio_value(&mut ns.kind, LayerKind::Terrain, "Terreno");
                    });
                    ui.end_row();
                    if ns.kind == LayerKind::Terrain {
                        ui.label("Codifica");
                        ui.horizontal(|ui| {
                            ui.radio_value(&mut ns.terrain_encoding, TerrainEncoding::Terrarium, "Terrarium");
                            ui.radio_value(&mut ns.terrain_encoding, TerrainEncoding::MapboxRgb, "Mapbox/MapTiler RGB");
                        });
                        ui.end_row();
                    }
                    ui.label("Zoom max");
                    ui.add(egui::DragValue::new(&mut ns.max_zoom).range(1..=23));
                    ui.end_row();
                    ui.label("Sottodomini");
                    let mut subs = ns.subdomains.join(",");
                    if ui.add(egui::TextEdit::singleline(&mut subs).hint_text("a,b,c")).changed() {
                        ns.subdomains = subs.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
                    }
                    ui.end_row();
                    ui.label("Chiave API");
                    ui.add(egui::TextEdit::singleline(&mut ns.api_key).password(true));
                    ui.end_row();
                    ui.label("Attribuzione");
                    ui.text_edit_singleline(&mut ns.attribution);
                    ui.end_row();
                });
                let valid = self.new_source.url.starts_with("http") && self.new_source.url.contains("{z}") || self.new_source.url.contains("{TileMatrix}") || self.new_source.url.contains("{quadkey}");
                if ui.add_enabled(valid, egui::Button::new("➕ Aggiungi")).clicked() {
                    let mut s = self.new_source.clone();
                    s.builtin = false;
                    s.id = format!("custom-{}", self.settings.sources.len() + 1);
                    while self.settings.source(&s.id).is_some() {
                        s.id.push('x');
                    }
                    if s.kind == LayerKind::Imagery {
                        self.settings.imagery_id = s.id.clone();
                    }
                    self.settings.sources.push(s);
                    changed = true;
                }
            });
            egui::CollapsingHeader::new("Cache").show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label("Dimensione massima (MB)");
                    ui.add(egui::DragValue::new(&mut self.settings.cache_max_mb).range(256..=200_000).speed(64));
                });
                let size = *self.cache_size_mb.lock();
                ui.horizontal(|ui| {
                    match size {
                        Some(mb) => ui.label(format!("Occupata: {mb} MB")),
                        None => ui.label("Occupata: —"),
                    };
                    if ui.button("Calcola").clicked() {
                        let slot = self.cache_size_mb.clone();
                        let cache = self.globe.loader().http().cache.clone();
                        std::thread::spawn(move || *slot.lock() = Some(cache.size() / 1_048_576));
                    }
                    if ui.button("Svuota cache").clicked() {
                        let cache = self.globe.loader().http().cache.clone();
                        std::thread::spawn(move || cache.clear());
                        *self.cache_size_mb.lock() = Some(0);
                    }
                });
                ui.label(RichText::new(self.paths.cache_dir.display().to_string()).small().weak());
            });
        });
        if changed {
            self.apply_settings();
        }
        if self.show_settings && !open {
            self.settings.save(&self.paths);
        }
        self.show_settings = open;
    }
}

fn color_row(ui: &mut egui::Ui, label: &str, c: &mut Color) -> bool {
    ui.label(label);
    let mut cc = c32(*c);
    let changed = egui::color_picker::color_edit_button_srgba(
        ui,
        &mut cc,
        egui::color_picker::Alpha::OnlyBlend,
    )
    .changed();
    if changed {
        *c = kml_color(cc);
    }
    ui.end_row();
    changed
}

/// Alpha of a KML color as a percentage slider.
fn opacity_row(ui: &mut egui::Ui, label: &str, c: &mut Color) -> bool {
    ui.label(label);
    let mut pct = (c.a as f32 / 255.0 * 100.0).round();
    let changed = ui
        .add(
            egui::Slider::new(&mut pct, 0.0..=100.0)
                .suffix(" %")
                .integer(),
        )
        .changed();
    if changed {
        c.a = (pct / 100.0 * 255.0).round() as u8;
    }
    ui.end_row();
    changed
}

fn altitude_combo(ui: &mut egui::Ui, id: &str, m: &mut AltitudeMode) -> bool {
    let label = |m: AltitudeMode| match m {
        AltitudeMode::ClampToGround => "Al suolo",
        AltitudeMode::RelativeToGround => "Relativa al suolo",
        AltitudeMode::Absolute => "Assoluta",
        AltitudeMode::ClampToSeaFloor => "Al fondale",
        AltitudeMode::RelativeToSeaFloor => "Relativa al fondale",
    };
    let mut changed = false;
    egui::ComboBox::from_id_salt(id)
        .selected_text(label(*m))
        .show_ui(ui, |ui| {
            for v in [
                AltitudeMode::ClampToGround,
                AltitudeMode::RelativeToGround,
                AltitudeMode::Absolute,
            ] {
                changed |= ui.selectable_value(m, v, label(v)).changed();
            }
        });
    changed
}

fn tree_node(
    ui: &mut egui::Ui,
    f: &Feature,
    fref: FeatureRef,
    title: Option<&str>,
    selected: Option<&FeatureRef>,
    actions: &mut Vec<TreeAction>,
    my_places: bool,
) {
    let is_root = fref.path.is_empty();
    let name = title.map(str::to_string).unwrap_or_else(|| {
        let n = f.name();
        if n.is_empty() {
            format!("({})", f.kind_name())
        } else {
            n.to_string()
        }
    });
    let id = ui.make_persistent_id(("tree", fref.layer, &fref.path));
    let row = |ui: &mut egui::Ui, actions: &mut Vec<TreeAction>| {
        let mut vis = f.common().visibility;
        if ui.checkbox(&mut vis, "").changed() {
            actions.push(TreeAction::SetVisible(fref.clone(), vis));
        }
        let is_sel = selected == Some(&fref);
        let text = format!("{} {}", kind_icon(f), name);
        let drag_id = egui::Id::unique(("drag", fref.layer, &fref.path));
        let inner = if is_root {
            ui.selectable_label(is_sel, RichText::new(text).strong())
        } else {
            ui.dnd_drag_source(drag_id, fref.clone(), |ui| {
                ui.selectable_label(is_sel, text)
            })
            .inner
        };
        if inner.clicked() {
            actions.push(TreeAction::Select(fref.clone()));
        }
        if inner.double_clicked() {
            actions.push(TreeAction::FlyTo(fref.clone()));
        }
        if matches!(f, Feature::Container(_))
            && let Some(p) = inner.dnd_release_payload::<FeatureRef>()
        {
            actions.push(TreeAction::MoveInto((*p).clone(), fref.clone()));
        }
        inner.context_menu(|ui| {
            if ui.button("🎯 Vola qui").clicked() {
                actions.push(TreeAction::FlyTo(fref.clone()));
                ui.close();
            }
            if !is_root && ui.button("Proprietà…").clicked() {
                actions.push(TreeAction::Props(fref.clone()));
                ui.close();
            }
            if editable_on_globe(f) && ui.button("✏ Modifica sul globo").clicked() {
                actions.push(TreeAction::EditOnGlobe(fref.clone()));
                ui.close();
            }
            if has_line(f) && ui.button("📈 Profilo altimetrico").clicked() {
                actions.push(TreeAction::Profile(fref.clone()));
                ui.close();
            }
            if matches!(f, Feature::Container(_)) && ui.button("📁 Aggiungi cartella").clicked() {
                actions.push(TreeAction::AddFolder(fref.clone()));
                ui.close();
            }
            if ui.button("💾 Salva luogo come…").clicked() {
                actions.push(TreeAction::SaveAs(fref.clone()));
                ui.close();
            }
            if !is_root {
                ui.separator();
                if ui.button("⬆ Sposta su").clicked() {
                    actions.push(TreeAction::Move(fref.clone(), -1));
                    ui.close();
                }
                if ui.button("⬇ Sposta giù").clicked() {
                    actions.push(TreeAction::Move(fref.clone(), 1));
                    ui.close();
                }
                if !my_places && ui.button("➡ Copia in I miei luoghi").clicked() {
                    actions.push(TreeAction::ToMyPlaces(fref.clone()));
                    ui.close();
                }
                ui.separator();
                if ui.button("🗑 Elimina").clicked() {
                    actions.push(TreeAction::Delete(fref.clone()));
                    ui.close();
                }
            } else if !my_places {
                ui.separator();
                if ui.button("➡ Sposta tutto in I miei luoghi").clicked() {
                    actions.push(TreeAction::ToMyPlaces(fref.clone()));
                    ui.close();
                }
                if ui.button("✖ Chiudi livello").clicked() {
                    actions.push(TreeAction::CloseLayer(fref.layer));
                    ui.close();
                }
            }
        });
    };
    match f {
        Feature::Container(c) => {
            let default_open = is_root || c.common.open;
            egui::collapsing_header::CollapsingState::load_with_default_open(
                ui.ctx(),
                id,
                default_open,
            )
            .show_header(ui, |ui| row(ui, actions))
            .body(|ui| {
                for (i, ch) in c.children.iter().enumerate() {
                    tree_node(ui, ch, fref.child(i), None, selected, actions, my_places);
                }
            });
        }
        _ => {
            ui.horizontal(|ui| {
                ui.add_space(18.0);
                row(ui, actions);
            });
        }
    }
}

/// Grid of standard icons plus "default", "from file" and "from URL" choices.
/// A choice is reported in `chosen` (`Some(None)` = built-in pin).
fn icon_picker_ui(
    ui: &mut egui::Ui,
    palette: &[PaletteGroup],
    current: Option<&str>,
    url: &mut String,
    icons_dir: &std::path::Path,
    chosen: &mut Option<Option<String>>,
    error: &mut Option<String>,
) {
    egui::Frame::group(ui.style()).show(ui, |ui| {
        egui::ScrollArea::vertical()
            .max_height(240.0)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                for (group, items) in palette {
                    ui.label(RichText::new(*group).small().weak());
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = egui::vec2(2.0, 2.0);
                        for (href, tex) in items {
                            let selected = current == Some(href.as_str());
                            let name = href
                                .rsplit('/')
                                .next()
                                .unwrap_or_default()
                                .trim_end_matches(".png");
                            let r = match tex {
                                Some(t) => ui.add(
                                    egui::Button::image(egui::Image::new((
                                        *t,
                                        egui::vec2(24.0, 24.0),
                                    )))
                                    .selected(selected),
                                ),
                                None => ui.add_sized([30.0, 30.0], egui::Button::new("…")),
                            };
                            if r.on_hover_text(name).clicked() {
                                *chosen = Some(Some(href.clone()));
                            }
                        }
                    });
                }
            });
        ui.separator();
        ui.horizontal(|ui| {
            if ui
                .button("📍 Predefinita")
                .on_hover_text("Puntina disegnata da Galileo, senza immagine")
                .clicked()
            {
                *chosen = Some(None);
            }
            if ui
                .button("📂 Da file…")
                .on_hover_text(
                    "PNG, JPEG, GIF, BMP o WebP: viene copiata nella cartella delle icone e inclusa nei KMZ esportati",
                )
                .clicked()
                && let Some(p) = rfd::FileDialog::new()
                    .set_title("Scegli un'icona")
                    .add_filter("Immagini", &["png", "jpg", "jpeg", "gif", "bmp", "webp"])
                    .pick_file()
            {
                match icons::import_icon(icons_dir, &p) {
                    Ok(h) => *chosen = Some(Some(h)),
                    Err(e) => *error = Some(format!("Icona non valida: {e}")),
                }
            }
        });
        ui.horizontal(|ui| {
            ui.label("URL");
            let resp = ui.add(
                egui::TextEdit::singleline(url)
                    .hint_text("https://…/icona.png")
                    .desired_width(200.0),
            );
            let enter = resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if (ui.button("Usa").clicked() || enter) && !url.trim().is_empty() {
                *chosen = Some(Some(url.trim().to_string()));
            }
        });
    });
}

/// Placemarks whose position or vertices can be dragged on the globe.
fn editable_on_globe(f: &Feature) -> bool {
    matches!(
        f,
        Feature::Placemark(galileo_kml::Placemark {
            geometry: Some(Geometry::Point(_) | Geometry::LineString(_) | Geometry::Polygon(_)),
            ..
        })
    )
}

/// Icon group of the picker: title and `(href, texture if loaded)`.
type PaletteGroup = (&'static str, Vec<(String, Option<egui::TextureId>)>);

/// Placemarks with a line that has an elevation profile.
fn has_line(f: &Feature) -> bool {
    fn line(g: &Geometry) -> bool {
        match g {
            Geometry::LineString(_) | Geometry::Track { .. } => true,
            Geometry::MultiGeometry(gs) => gs.iter().any(line),
            _ => false,
        }
    }
    matches!(f, Feature::Placemark(p) if p.geometry.as_ref().is_some_and(line))
}
