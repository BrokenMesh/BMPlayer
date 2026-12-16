//! The folder gallery overlay: grid of thumbnails or detailed list.

use std::path::{Path, PathBuf};

use egui::{Align2, Color32, CornerRadius, FontId, Key, Modifiers, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, Vec2};
use egui_phosphor::regular as icon;

use crate::media::{self, Entry, Filter, Kind, SortKey};
use crate::settings::{GalleryView, Settings};
use crate::thumbs::Thumbnailer;
use crate::ui_util::{self, ACCENT, OVERLAY, TEXT, TEXT_DIM};

pub enum Action {
    Open(PathBuf),
    OpenFolderDialog,
    Close,
}

#[derive(Default)]
pub struct Gallery {
    pub open: bool,
    pub dir: Option<PathBuf>,
    entries: Vec<Entry>,
    listed: Option<(PathBuf, Filter, SortKey, bool)>,
    selected: Option<usize>,
    scroll_to_selected: bool,
    /// Name of the folder we came from when going up, to select it.
    select_name: Option<PathBuf>,
}

impl Gallery {
    pub fn show_dir(&mut self, dir: &Path, select: Option<&Path>) {
        self.open = true;
        if self.dir.as_deref() != Some(dir) {
            self.dir = Some(dir.to_path_buf());
            self.selected = None;
        }
        self.listed = None; // always refresh on open
        self.select_name = select.map(|p| p.to_path_buf());
        self.scroll_to_selected = true;
    }

    pub fn close(&mut self) {
        self.open = false;
    }

    fn ensure_listed(&mut self, s: &Settings) {
        let Some(dir) = self.dir.clone() else { return };
        let key = (dir.clone(), s.filter, s.sort, s.sort_desc);
        if self.listed.as_ref() == Some(&key) {
            return;
        }
        let prev_sel = self.selected.and_then(|i| self.entries.get(i)).map(|e| e.path.clone());
        self.entries = media::list_dir(&dir, s.filter, s.sort, s.sort_desc, true);
        self.listed = Some(key);
        let want = self.select_name.take().or(prev_sel);
        self.selected = want.and_then(|w| self.entries.iter().position(|e| e.path == w));
        self.scroll_to_selected = true;
    }

    fn go_up(&mut self) {
        if let Some(dir) = self.dir.clone() {
            if let Some(parent) = dir.parent() {
                self.dir = Some(parent.to_path_buf());
                self.select_name = Some(dir);
                self.listed = None;
                self.selected = None;
            }
        }
    }

    fn enter(&mut self, idx: usize) -> Option<Action> {
        let e = self.entries.get(idx)?.clone();
        if e.is_dir() {
            self.dir = Some(e.path);
            self.listed = None;
            self.selected = None;
            None
        } else {
            Some(Action::Open(e.path))
        }
    }

    fn handle_keys(&mut self, ctx: &egui::Context, cols: usize) -> Option<Action> {
        if ctx.text_edit_focused() {
            return None;
        }
        let n = self.entries.len();
        let mut act = None;
        ctx.input_mut(|i| {
            let mv = |delta: isize, sel: &mut Option<usize>| {
                if n == 0 {
                    return;
                }
                let cur = sel.map(|s| s as isize).unwrap_or(-1);
                let next = if cur < 0 { 0 } else { (cur + delta).clamp(0, n as isize - 1) };
                *sel = Some(next as usize);
            };
            if i.consume_key(Modifiers::NONE, Key::Escape) {
                act = Some(Action::Close);
            }
            if i.consume_key(Modifiers::NONE, Key::ArrowRight) {
                mv(1, &mut self.selected);
                self.scroll_to_selected = true;
            }
            if i.consume_key(Modifiers::NONE, Key::ArrowLeft) {
                mv(-1, &mut self.selected);
                self.scroll_to_selected = true;
            }
            if i.consume_key(Modifiers::NONE, Key::ArrowDown) {
                mv(cols as isize, &mut self.selected);
                self.scroll_to_selected = true;
            }
            if i.consume_key(Modifiers::NONE, Key::ArrowUp) {
                mv(-(cols as isize), &mut self.selected);
                self.scroll_to_selected = true;
            }
            if i.consume_key(Modifiers::NONE, Key::Home) && n > 0 {
                self.selected = Some(0);
                self.scroll_to_selected = true;
            }
            if i.consume_key(Modifiers::NONE, Key::End) && n > 0 {
                self.selected = Some(n - 1);
                self.scroll_to_selected = true;
            }
            if i.consume_key(Modifiers::NONE, Key::Backspace) || i.consume_key(Modifiers::ALT, Key::ArrowUp) {
                self.go_up();
            }
            if i.consume_key(Modifiers::NONE, Key::F5) {
                self.listed = None;
            }
        });
        if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter)) {
            if let Some(s) = self.selected {
                act = self.enter(s);
            }
        }
        act
    }

    pub fn ui(
        &mut self,
        ctx: &egui::Context,
        settings: &mut Settings,
        thumbs: &mut Thumbnailer,
        current: Option<&Path>,
    ) -> Option<Action> {
        if !self.open {
            return None;
        }
        self.ensure_listed(settings);
        if self.selected.is_none() && self.scroll_to_selected {
            if let Some(cur) = current {
                self.selected = self.entries.iter().position(|e| e.path == cur);
            }
        }
        let mut action = None;
        let screen = ctx.content_rect();
        egui::Area::new(egui::Id::unique("gallery"))
            .order(egui::Order::Foreground)
            .fixed_pos(screen.min)
            .show(ctx, |ui| {
                ui.set_min_size(screen.size());
                ui.set_max_size(screen.size());
                ui.painter().rect_filled(screen, CornerRadius::ZERO, OVERLAY);
                // Swallow clicks on the backdrop.
                ui.interact(screen, ui.scope_id().with("backdrop"), Sense::click());
                let inner = screen.shrink2(Vec2::new(20.0, 12.0));
                ui.scope_builder(egui::UiBuilder::new().max_rect(inner), |ui| {
                    if let Some(a) = self.toolbar(ui, settings) {
                        action = Some(a);
                    }
                    ui.add_space(8.0);
                    let cols;
                    let a = match settings.gallery_view {
                        GalleryView::Grid => {
                            let tile_w = settings.thumb_size;
                            let gap = 12.0;
                            cols = (((ui.available_width() + gap) / (tile_w + gap)).floor() as usize).max(1);
                            self.grid(ui, settings, thumbs, current, cols, gap)
                        }
                        GalleryView::List => {
                            cols = 1;
                            self.list(ui, settings, thumbs, current)
                        }
                    };
                    if a.is_some() {
                        action = a;
                    }
                    if action.is_none() {
                        action = self.handle_keys(ui.ctx(), cols);
                    }
                });
            });
        if let Some(Action::Close) = action {
            self.open = false;
        }
        action
    }

    fn toolbar(&mut self, ui: &mut Ui, s: &mut Settings) -> Option<Action> {
        let mut action = None;
        let (bar, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 40.0), Sense::hover());

        // Right group first, so the breadcrumb can use whatever space is left.
        let mut right = ui.new_child(egui::UiBuilder::new().max_rect(bar).layout(egui::Layout::right_to_left(egui::Align::Center)));
        {
            let ui = &mut right;
            if ui_util::icon_button(ui, icon::X, 18.0, "Close (Esc)").clicked() {
                action = Some(Action::Close);
            }
            ui.add_space(6.0);
            let is_list = s.gallery_view == GalleryView::List;
            if ui_util::icon_button_ex(ui, icon::LIST, 18.0, "List view", is_list, true).clicked() {
                s.gallery_view = GalleryView::List;
                self.scroll_to_selected = true;
            }
            if ui_util::icon_button_ex(ui, icon::SQUARES_FOUR, 18.0, "Grid view", !is_list, true).clicked() {
                s.gallery_view = GalleryView::Grid;
                self.scroll_to_selected = true;
            }
            if !is_list {
                ui.spacing_mut().slider_width = 90.0;
                ui.add(egui::Slider::new(&mut s.thumb_size, 120.0..=360.0).show_value(false)).on_hover_text("Thumbnail size");
                ui.label(egui::RichText::new(icon::MAGNIFYING_GLASS_PLUS).color(TEXT_DIM));
            }
            ui.add_space(8.0);
            let sort_icon = if s.sort_desc { icon::SORT_DESCENDING } else { icon::SORT_ASCENDING };
            if ui_util::icon_button(ui, sort_icon, 18.0, if s.sort_desc { "Descending" } else { "Ascending" }).clicked() {
                s.sort_desc = !s.sort_desc;
            }
            egui::ComboBox::from_id_salt("gallery-sort").selected_text(s.sort.label()).width(130.0).show_ui(ui, |ui| {
                for k in SortKey::ALL {
                    ui.selectable_value(&mut s.sort, k, k.label());
                }
            });
            ui.add_space(8.0);
            let idx = match s.filter {
                Filter::All => 0,
                Filter::Videos => 1,
                Filter::Images => 2,
            };
            if let Some(i) = ui_util::segmented(ui, &["All", "Videos", "Images"], idx) {
                s.filter = [Filter::All, Filter::Videos, Filter::Images][i];
            }
            ui.add_space(8.0);
            let files = self.entries.iter().filter(|e| !e.is_dir()).count();
            ui.label(egui::RichText::new(format!("{files} items")).color(TEXT_DIM));
        }
        let used = right.min_rect().width();
        let left_rect = Rect::from_min_max(bar.min, Pos2::new((bar.right() - used - 16.0).max(bar.left()), bar.bottom()));
        let mut left = ui.new_child(egui::UiBuilder::new().max_rect(left_rect).layout(egui::Layout::left_to_right(egui::Align::Center)));
        left.set_clip_rect(left_rect);
        let ui = &mut left;
        let has_parent = self.dir.as_ref().and_then(|d| d.parent()).is_some();
        if ui_util::icon_button_ex(ui, icon::ARROW_UP, 18.0, "Parent folder (Backspace)", false, has_parent).clicked() {
            self.go_up();
        }
        if ui_util::icon_button(ui, icon::FOLDER_OPEN, 18.0, "Open folder…").clicked() {
            action = Some(Action::OpenFolderDialog);
        }
        ui.add_space(4.0);
        if let Some(dir) = self.dir.clone() {
            let comps: Vec<PathBuf> = dir.ancestors().map(|p| p.to_path_buf()).collect::<Vec<_>>().into_iter().rev().collect();
            let name_of = |p: &Path| {
                p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| p.to_string_lossy().into_owned())
            };
            // Keep as many trailing components as fit.
            let avail = ui.available_width() - 30.0;
            let mut width = 0.0;
            let mut skip = comps.len();
            for (k, p) in comps.iter().enumerate().rev() {
                let w = ui.painter().layout_no_wrap(ui_util::truncate(&name_of(p), 32), FontId::proportional(15.0), TEXT).size().x + 26.0;
                if width + w > avail && skip < comps.len() {
                    break;
                }
                width += w;
                skip = k;
            }
            if skip > 0 {
                ui.label(egui::RichText::new("…").color(TEXT_DIM));
            }
            for (k, p) in comps.iter().enumerate().skip(skip) {
                let last = k + 1 == comps.len();
                let text = egui::RichText::new(ui_util::truncate(&name_of(p), 32)).size(15.0).color(if last { TEXT } else { TEXT_DIM });
                if ui.add(egui::Label::new(text).sense(Sense::click())).on_hover_text(p.to_string_lossy()).clicked() && !last {
                    self.dir = Some(p.clone());
                    self.select_name = comps.get(k + 1).cloned();
                    self.listed = None;
                    self.selected = None;
                }
                if !last {
                    ui.label(egui::RichText::new(icon::CARET_RIGHT).color(TEXT_DIM));
                }
            }
        }
        action
    }

    fn grid(
        &mut self,
        ui: &mut Ui,
        s: &Settings,
        thumbs: &mut Thumbnailer,
        current: Option<&Path>,
        cols: usize,
        gap: f32,
    ) -> Option<Action> {
        let mut action = None;
        let tile_w = ((ui.available_width() + gap) / cols as f32 - gap).max(80.0);
        let thumb_h = (tile_w * 9.0 / 16.0).round();
        let tile_h = thumb_h + 44.0;
        let rows = self.entries.len().div_ceil(cols);
        if self.entries.is_empty() {
            empty_message(ui);
            return None;
        }
        let mut sa = egui::ScrollArea::vertical().auto_shrink([false, false]);
        if self.scroll_to_selected {
            if let Some(sel) = self.selected {
                let row = sel / cols;
                let y = row as f32 * (tile_h + gap);
                let view_h = ui.available_height();
                sa = sa.vertical_scroll_offset((y - view_h * 0.5 + tile_h * 0.5).max(0.0));
            }
            self.scroll_to_selected = false;
        }
        sa.show_rows(ui, tile_h, rows, |ui, range| {
            ui.spacing_mut().item_spacing = Vec2::new(gap, gap);
            for row in range {
                ui.horizontal(|ui| {
                    for col in 0..cols {
                        let idx = row * cols + col;
                        let Some(entry) = self.entries.get(idx).cloned() else { break };
                        let (rect, resp) = ui.allocate_exact_size(Vec2::new(tile_w, tile_h), Sense::click());
                        let is_current = current == Some(entry.path.as_path());
                        let is_sel = self.selected == Some(idx);
                        paint_tile(ui, rect, &resp, &entry, thumbs, thumb_h, is_current, is_sel);
                        if resp.hovered() {
                            self.selected = Some(idx);
                        }
                        if resp.clicked() {
                            if let Some(a) = self.enter(idx) {
                                action = Some(a);
                            }
                        }
                        resp.on_hover_text_at_pointer(&entry.name);
                    }
                });
            }
        });
        let _ = s;
        action
    }

    fn list(&mut self, ui: &mut Ui, s: &mut Settings, thumbs: &mut Thumbnailer, current: Option<&Path>) -> Option<Action> {
        let mut action = None;
        let row_h = 44.0;
        let width = ui.available_width();
        // Column layout: [thumb 64][name flex][length 90][resolution 110][size 90][date 150]
        let cols = [76.0, 0.0, 90.0, 110.0, 90.0, 150.0];
        let fixed: f32 = cols.iter().sum();
        let name_w = (width - fixed - 16.0).max(150.0);
        let widths = [cols[0], name_w, cols[2], cols[3], cols[4], cols[5]];
        // Header
        let (hrect, _) = ui.allocate_exact_size(Vec2::new(width, 28.0), Sense::hover());
        let headers: [(&str, Option<SortKey>); 6] = [
            ("", None),
            ("Name", Some(SortKey::Name)),
            ("Length", None),
            ("Resolution", None),
            ("Size", Some(SortKey::Size)),
            ("Date modified", Some(SortKey::Date)),
        ];
        let mut x = hrect.left();
        for (i, (h, key)) in headers.iter().enumerate() {
            let r = Rect::from_min_size(Pos2::new(x, hrect.top()), Vec2::new(widths[i], hrect.height()));
            if let Some(k) = key {
                let resp = ui.interact(r, ui.scope_id().with(("hdr", i)), Sense::click());
                if resp.clicked() {
                    if s.sort == *k {
                        s.sort_desc = !s.sort_desc;
                    } else {
                        s.sort = *k;
                        s.sort_desc = false;
                    }
                }
                if resp.hovered() {
                    ui.painter().rect_filled(r, CornerRadius::same(4), Color32::from_white_alpha(10));
                }
            }
            let mut label = h.to_string();
            if key.is_some() && Some(s.sort) == *key {
                label.push(' ');
                label.push_str(if s.sort_desc { icon::CARET_DOWN } else { icon::CARET_UP });
            }
            ui.painter().text(Pos2::new(r.left() + 8.0, r.center().y), Align2::LEFT_CENTER, label, FontId::proportional(12.5), TEXT_DIM);
            x += widths[i];
        }
        ui.painter().line_segment(
            [Pos2::new(hrect.left(), hrect.bottom()), Pos2::new(hrect.right(), hrect.bottom())],
            Stroke::new(1.0, Color32::from_gray(60)),
        );
        if self.entries.is_empty() {
            empty_message(ui);
            return None;
        }
        let mut sa = egui::ScrollArea::vertical().auto_shrink([false, false]);
        if self.scroll_to_selected {
            if let Some(sel) = self.selected {
                let y = sel as f32 * (row_h + 2.0);
                sa = sa.vertical_scroll_offset((y - ui.available_height() * 0.5).max(0.0));
            }
            self.scroll_to_selected = false;
        }
        sa.show_rows(ui, row_h, self.entries.len(), |ui, range| {
            ui.spacing_mut().item_spacing.y = 2.0;
            for idx in range {
                let entry = self.entries[idx].clone();
                let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, row_h), Sense::click());
                let is_current = current == Some(entry.path.as_path());
                let is_sel = self.selected == Some(idx);
                let p = ui.painter();
                if is_sel || resp.hovered() {
                    p.rect_filled(rect, CornerRadius::same(5), Color32::from_white_alpha(14));
                }
                if is_current {
                    p.rect_filled(
                        Rect::from_min_size(rect.min + Vec2::new(0.0, 10.0), Vec2::new(3.0, row_h - 20.0)),
                        CornerRadius::same(2),
                        ACCENT,
                    );
                }
                let mut x = rect.left();
                // Thumbnail / icon
                let tr = Rect::from_center_size(Pos2::new(x + widths[0] * 0.5, rect.center().y), Vec2::new(64.0, 36.0));
                let thumb = entry.kind.and_then(|k| thumbs.get(&entry.path, k));
                match (entry.kind, thumb.and_then(|t| t.texture.as_ref())) {
                    (Some(_), Some(tex)) => {
                        p.rect_filled(tr, CornerRadius::same(3), Color32::BLACK);
                        let fit = fit_rect(tr, tex.resolution_vec2());
                        p.image(tex.id(), fit, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
                    }
                    (k, _) => {
                        p.text(tr.center(), Align2::CENTER_CENTER, kind_icon(k), FontId::proportional(22.0), TEXT_DIM);
                    }
                }
                x += widths[0];
                let color = if is_current { ACCENT } else { TEXT };
                let name_galley = p.layout(entry.name.clone(), FontId::proportional(14.0), color, widths[1] - 12.0);
                let name_galley = if name_galley.rows.len() > 1 {
                    let mut job = egui::text::LayoutJob::simple_singleline(entry.name.clone(), FontId::proportional(14.0), color);
                    job.wrap = egui::text::TextWrapping::truncate_at_width(widths[1] - 12.0);
                    ui.fonts_mut(|f| f.layout_job(job))
                } else {
                    name_galley
                };
                p.galley(Pos2::new(x + 8.0, rect.center().y - name_galley.size().y * 0.5), name_galley, color);
                x += widths[1];
                let t = thumbs.peek(&entry.path);
                let length = t.and_then(|t| t.duration).map(media::format_time).unwrap_or_default();
                let res = t.and_then(|t| t.size).map(|(w, h)| format!("{w} × {h}")).unwrap_or_default();
                let size = if entry.is_dir() { String::new() } else { media::format_size(entry.size) };
                for (i, txt) in [(2, length), (3, res), (4, size), (5, media::format_date(entry.modified))] {
                    p.text(Pos2::new(x + 8.0, rect.center().y), Align2::LEFT_CENTER, txt, FontId::proportional(13.0), TEXT_DIM);
                    x += widths[i];
                }
                if resp.hovered() {
                    self.selected = Some(idx);
                }
                if resp.clicked() {
                    if let Some(a) = self.enter(idx) {
                        action = Some(a);
                    }
                }
            }
        });
        action
    }
}

fn empty_message(ui: &mut Ui) {
    ui.add_space(60.0);
    ui.vertical_centered(|ui| {
        ui.label(egui::RichText::new(icon::FOLDER_OPEN).size(48.0).color(TEXT_DIM));
        ui.label(egui::RichText::new("No media in this folder").color(TEXT_DIM));
    });
}

fn kind_icon(k: Option<Kind>) -> &'static str {
    match k {
        None => icon::FOLDER,
        Some(Kind::Video) => icon::FILM_STRIP,
        Some(Kind::Audio) => icon::MUSIC_NOTE,
        Some(Kind::Image | Kind::MpvImage) => icon::IMAGE,
    }
}

fn fit_rect(area: Rect, size: Vec2) -> Rect {
    let s = (area.width() / size.x).min(area.height() / size.y);
    Rect::from_center_size(area.center(), size * s)
}

#[allow(clippy::too_many_arguments)]
fn paint_tile(
    ui: &mut Ui,
    rect: Rect,
    resp: &egui::Response,
    entry: &Entry,
    thumbs: &mut Thumbnailer,
    thumb_h: f32,
    is_current: bool,
    is_sel: bool,
) {
    if !ui.is_rect_visible(rect) {
        return;
    }
    let thumb_rect = Rect::from_min_size(rect.min, Vec2::new(rect.width(), thumb_h));
    let hovered = resp.hovered() || is_sel;
    let thumb = entry.kind.and_then(|k| thumbs.get(&entry.path, k));
    let p = ui.painter();
    if hovered {
        p.rect_filled(rect.expand(4.0), CornerRadius::same(8), Color32::from_white_alpha(14));
    }
    p.rect_filled(thumb_rect, CornerRadius::same(6), Color32::from_rgb(10, 10, 10));
    match (entry.kind, thumb) {
        (Some(_), Some(t)) if t.texture.is_some() => {
            let tex = t.texture.as_ref().unwrap();
            let fit = fit_rect(thumb_rect, tex.resolution_vec2());
            p.image(tex.id(), fit, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
            if let Some(d) = t.duration.filter(|_| entry.kind == Some(Kind::Video) || entry.kind == Some(Kind::Audio)) {
                badge(p, thumb_rect, &media::format_time(d));
            }
        }
        (Some(k), Some(t)) => {
            p.text(thumb_rect.center(), Align2::CENTER_CENTER, kind_icon(Some(k)), FontId::proportional(40.0), TEXT_DIM);
            if let Some(d) = t.duration {
                badge(p, thumb_rect, &media::format_time(d));
            }
        }
        (Some(k), None) => {
            p.text(thumb_rect.center(), Align2::CENTER_CENTER, kind_icon(Some(k)), FontId::proportional(32.0), Color32::from_gray(70));
        }
        (None, _) => {
            p.text(thumb_rect.center(), Align2::CENTER_CENTER, icon::FOLDER, FontId::proportional(56.0), Color32::from_rgb(230, 180, 80));
        }
    }
    if is_current {
        p.rect_stroke(thumb_rect, CornerRadius::same(6), Stroke::new(2.5, ACCENT), StrokeKind::Outside);
    }
    // Name, two lines max.
    let color = if is_current { ACCENT } else { TEXT };
    let mut job = egui::text::LayoutJob::single_section(entry.name.clone(), egui::TextFormat::simple(FontId::proportional(13.0), color));
    job.wrap = egui::text::TextWrapping { max_width: rect.width() - 4.0, max_rows: 2, break_anywhere: true, overflow_character: Some('…') };
    let galley = ui.fonts_mut(|f| f.layout_job(job));
    ui.painter().galley(Pos2::new(rect.left() + 2.0, thumb_rect.bottom() + 5.0), galley, color);
}

fn badge(p: &egui::Painter, thumb_rect: Rect, text: &str) {
    let galley = p.layout_no_wrap(text.to_string(), FontId::proportional(11.5), Color32::WHITE);
    let size = galley.size() + Vec2::new(10.0, 4.0);
    let r = Rect::from_min_size(thumb_rect.max - size - Vec2::splat(6.0), size);
    p.rect_filled(r, CornerRadius::same(4), Color32::from_black_alpha(190));
    p.galley(r.min + Vec2::new(5.0, 2.0), galley, Color32::WHITE);
}
