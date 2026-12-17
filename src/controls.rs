//! The bottom control bar: seek bar, transport buttons, track/volume/menu controls.

use egui::{
    Align, Align2, Color32, CornerRadius, FontId, Layout, Mesh, Pos2, Rect, RichText, Sense, Stroke, Ui, UiBuilder,
    Vec2, containers::PopupCloseBehavior,
};
use egui_phosphor::regular as icon;

use crate::app::{App, file_name};
use crate::media::{self, Kind};
use crate::player::{Aspect, TrackType};
use crate::thumbs::{PREVIEW_H, PREVIEW_W};
use crate::ui_util::{self, ACCENT, PANEL, TEXT, TEXT_DIM};

const SPEEDS: [f64; 9] = [0.25, 0.5, 0.75, 1.0, 1.25, 1.5, 1.75, 2.0, 3.0];

impl App {
    pub(crate) fn controls_ui(&mut self, ui: &mut Ui, rect: Rect) {
        let p = ui.painter();
        if self.fullscreen {
            // Gradient from transparent to dark so it blends over the video.
            let mut mesh = Mesh::default();
            let top = Color32::from_black_alpha(0);
            let bottom = Color32::from_black_alpha(215);
            let r = rect.expand2(Vec2::new(0.0, 30.0)).intersect(Rect::from_min_max(Pos2::new(rect.left(), rect.top() - 30.0), rect.max));
            mesh.colored_vertex(r.left_top(), top);
            mesh.colored_vertex(r.right_top(), top);
            mesh.colored_vertex(r.left_bottom(), bottom);
            mesh.colored_vertex(r.right_bottom(), bottom);
            mesh.add_triangle(0, 1, 2);
            mesh.add_triangle(1, 2, 3);
            p.add(mesh);
        } else {
            p.rect_filled(rect, CornerRadius::ZERO, PANEL);
        }
        // Swallow clicks on the bar background so they don't reach the video.
        ui.interact(rect, ui.scope_id().with("controls-bg"), Sense::click());

        let inner = rect.shrink2(Vec2::new(16.0, 6.0));
        let row1 = Rect::from_min_size(inner.min, Vec2::new(inner.width(), 30.0));
        let row2 = Rect::from_min_max(Pos2::new(inner.left(), row1.bottom() + 2.0), inner.max);

        let kind = self.current_kind();
        match kind {
            Some(Kind::Video | Kind::Audio) => self.seek_row(ui, row1),
            Some(Kind::Image | Kind::MpvImage) => self.image_info_row(ui, row1),
            None => {}
        }

        let center_w = 250.0;
        let center = Rect::from_center_size(row2.center(), Vec2::new(center_w, row2.height()));
        let left = Rect::from_min_max(row2.min, Pos2::new(center.left() - 8.0, row2.bottom()));
        let right = Rect::from_min_max(Pos2::new(center.right() + 8.0, row2.top()), row2.max);

        // Left: title and position in folder.
        if let Some((path, _)) = &self.current {
            let mut ui_l = ui.new_child(UiBuilder::new().max_rect(left).layout(Layout::top_down(Align::Min)));
            ui_l.add_space(6.0);
            let name = file_name(path);
            let mut job = egui::text::LayoutJob::simple_singleline(name.clone(), FontId::proportional(15.0), TEXT);
            job.wrap = egui::text::TextWrapping::truncate_at_width(left.width().max(10.0));
            let galley = ui_l.fonts_mut(|f| f.layout_job(job));
            ui_l.add(egui::Label::new(galley).selectable(false)).on_hover_text(&name);
            let idx = self.playlist.iter().position(|p| p == path);
            if let Some(i) = idx {
                ui_l.label(RichText::new(format!("{} / {}", i + 1, self.playlist.len())).size(12.0).color(TEXT_DIM));
            }
        }

        if kind.is_some() {
            let mut ui_c = ui.new_child(UiBuilder::new().max_rect(center).layout(Layout::left_to_right(Align::Center)));
            ui_c.spacing_mut().item_spacing.x = 6.0;
            self.center_buttons(&mut ui_c, center);
        }

        let mut ui_r = ui.new_child(UiBuilder::new().max_rect(right).layout(Layout::right_to_left(Align::Center)));
        ui_r.spacing_mut().item_spacing.x = 2.0;
        self.right_buttons(&mut ui_r);
    }

    fn center_buttons(&mut self, ui: &mut Ui, rect: Rect) {
        let ctx = ui.ctx().clone();
        let kind = self.current_kind();
        // Center the group on its width as measured in the previous frame.
        let av = matches!(kind, Some(Kind::Video | Kind::Audio));
        let width_id = egui::Id::unique(("center-group-width", av));
        let group_w: f32 = ctx.data(|d| d.get_temp(width_id)).unwrap_or(if av { 210.0 } else { 190.0 });
        ui.add_space(((rect.width() - group_w) * 0.5).max(0.0));
        let start = ui.cursor().min.x;
        let has_prev = self.has_neighbour(-1);
        let has_next = self.has_neighbour(1);
        if ui_util::icon_button_ex(ui, icon::SKIP_BACK, 20.0, "Previous file (PageUp)", false, has_prev).clicked() {
            self.navigate(&ctx, -1);
        }
        if av {
            let back = self.settings.seek_back;
            let fwd = self.settings.seek_forward;
            if ui_util::skip_button(ui, false, back, &format!("Back {back} s (Ctrl+Left)")).clicked() {
                self.with_player(|p| p.seek_relative(-back));
            }
            let playing = self.player.as_ref().is_some_and(|p| !p.state.paused && !p.state.eof);
            if ui_util::play_button(ui, playing, if playing { "Pause (Space)" } else { "Play (Space)" }).clicked() {
                self.with_player(|p| p.toggle_pause());
            }
            if ui_util::skip_button(ui, true, fwd, &format!("Forward {fwd} s (Ctrl+Right)")).clicked() {
                self.with_player(|p| p.seek_relative(fwd));
            }
        } else {
            let has_img = self.image_size().is_some();
            if ui_util::icon_button_ex(ui, icon::MAGNIFYING_GLASS_MINUS, 20.0, "Zoom out (-)", false, has_img).clicked() {
                self.zoom_image(&ctx, 0.8);
            }
            let fit = self.zoom_state().scale.is_none();
            let (ic, tip) = if fit { (icon::FRAME_CORNERS, "Actual size (1)") } else { (icon::CORNERS_OUT, "Fit to window (0)") };
            if ui_util::icon_button_ex(ui, ic, 20.0, tip, false, has_img).clicked() {
                let ppp = ctx.pixels_per_point();
                if fit { self.zoom_state().set_actual_size(ppp) } else { self.zoom_state().reset() }
            }
            if ui_util::icon_button_ex(ui, icon::MAGNIFYING_GLASS_PLUS, 20.0, "Zoom in (+)", false, has_img).clicked() {
                self.zoom_image(&ctx, 1.25);
            }
        }
        let last = ui_util::icon_button_ex(ui, icon::SKIP_FORWARD, 20.0, "Next file (PageDown)", false, has_next);
        if last.clicked() {
            self.navigate(&ctx, 1);
        }
        let measured = last.rect.right() - start;
        if (measured - group_w).abs() > 0.5 {
            ctx.data_mut(|d| d.insert_temp(width_id, measured));
            ctx.request_repaint();
        }
    }

    fn right_buttons(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let av = self.is_av();
        // Right-to-left: the first added is the rightmost.
        let more = ui_util::icon_button(ui, icon::DOTS_THREE, 22.0, "More options");
        egui::Popup::menu(&more).style(ui_util::menu_style).show(|ui| self.more_menu(ui));

        let (fs_icon, fs_tip) = if self.fullscreen { (icon::ARROWS_IN, "Exit fullscreen (F)") } else { (icon::ARROWS_OUT, "Fullscreen (F)") };
        if ui_util::icon_button(ui, fs_icon, 20.0, fs_tip).clicked() {
            self.set_fullscreen(&ctx, !self.fullscreen);
        }
        if ui_util::icon_button_ex(ui, icon::SQUARES_FOUR, 20.0, "Folder gallery (G / Tab)", self.gallery.open, true).clicked() {
            self.toggle_gallery();
        }
        if !av {
            return;
        }
        let Some(player) = self.player.as_mut() else { return };
        ui.add_space(6.0);
        let mut vol = player.state.volume;
        let resp = ui_util::slim_slider(ui, &mut vol, 0.0..=200.0, 96.0, Some(100.0));
        if resp.dragged() || resp.clicked() {
            player.set_volume(vol.round());
        }
        resp.on_hover_text(format!("Volume {:.0}% (Up/Down, mouse wheel)", player.state.volume));
        let vol_icon = if player.state.muted || player.state.volume <= 0.0 {
            icon::SPEAKER_X
        } else if player.state.volume < 50.0 {
            icon::SPEAKER_LOW
        } else {
            icon::SPEAKER_HIGH
        };
        if ui_util::icon_button(ui, vol_icon, 20.0, "Mute (M)").clicked() {
            let m = !player.state.muted;
            player.set_mute(m);
        }
        let has_subs = player.state.tracks_of(TrackType::Sub).next().is_some();
        let cc = ui_util::icon_button_ex(ui, icon::CLOSED_CAPTIONING, 20.0, "Subtitles and audio tracks", has_subs && player.state.tracks_of(TrackType::Sub).any(|t| t.selected), true);
        egui::Popup::menu(&cc)
            .style(ui_util::menu_style)
            .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| self.tracks_menu(ui));

        let Some(player) = self.player.as_ref() else { return };
        let has_chapters = !player.state.chapters.is_empty();
        let speed = player.state.speed;
        if has_chapters {
            let ch = ui_util::icon_button(ui, icon::LIST_BULLETS, 20.0, "Chapters (Shift+PageUp/PageDown)");
            egui::Popup::menu(&ch).style(ui_util::menu_style).show(|ui| self.chapters_menu(ui));
        }
        if (speed - 1.0).abs() > 0.001 {
            ui.label(RichText::new(format!("{speed:.2}x")).color(ACCENT));
        }
    }

    fn tracks_menu(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        // Fixed width: the right-aligned delay controls would otherwise stretch the menu.
        ui.set_width(340.0);
        let mut load_sub = false;
        let Some(p) = self.player.as_mut() else { return };
        let subs: Vec<_> = p.state.tracks_of(TrackType::Sub).cloned().collect();
        let audio: Vec<_> = p.state.tracks_of(TrackType::Audio).cloned().collect();
        let video: Vec<_> = p.state.tracks_of(TrackType::Video).filter(|t| !t.album_art).cloned().collect();

        menu_heading(ui, "Subtitles");
        let none_selected = !subs.iter().any(|t| t.selected);
        if ui.selectable_label(none_selected, "Off").clicked() {
            p.select_track(TrackType::Sub, None);
        }
        for t in &subs {
            if ui.selectable_label(t.selected, t.label()).clicked() {
                p.select_track(TrackType::Sub, Some(t.id));
            }
        }
        if ui.button(format!("{}  Load subtitle file…", icon::FOLDER_OPEN)).clicked() {
            load_sub = true;
        }
        delay_row(ui, "Subtitle delay", p.state.sub_delay, |d| p.set_sub_delay(d));

        ui.separator();
        menu_heading(ui, "Audio");
        if audio.is_empty() {
            ui_util::menu_row(ui, |ui| ui.label(RichText::new("No audio").color(TEXT_DIM)));
        }
        for t in &audio {
            if ui.selectable_label(t.selected, t.label()).clicked() {
                p.select_track(TrackType::Audio, Some(t.id));
            }
        }
        delay_row(ui, "Audio delay", p.state.audio_delay, |d| p.set_audio_delay(d));

        if video.len() > 1 {
            ui.separator();
            menu_heading(ui, "Video");
            for t in &video {
                if ui.selectable_label(t.selected, t.label()).clicked() {
                    p.select_track(TrackType::Video, Some(t.id));
                }
            }
        }
        if load_sub {
            ui.close();
            self.open_subtitle_dialog(&ctx);
        }
    }

    fn chapters_menu(&mut self, ui: &mut Ui) {
        ui.set_min_width(260.0);
        let Some(p) = self.player.as_mut() else { return };
        let chapters = p.state.chapters.clone();
        let cur = p.state.chapter;
        egui::ScrollArea::vertical().max_height(400.0).show(ui, |ui| {
            for (i, c) in chapters.iter().enumerate() {
                let text = format!("{}   {}", media::format_time(c.time), c.title);
                if ui.selectable_label(i as i64 == cur, text).clicked() {
                    p.set_chapter(i as i64);
                    ui.close();
                }
            }
        });
    }

    fn more_menu(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        ui.set_min_width(250.0);
        let av = self.is_av();
        if ui.add(egui::Button::new(format!("{}  Properties", icon::INFO)).shortcut_text("Ctrl+I")).clicked() {
            self.show_props = true;
            ui.close();
        }
        if av {
            if let Some(p) = self.player.as_mut() {
                ui.menu_button(format!("{}  Speed", icon::GAUGE), |ui| {
                    for s in SPEEDS {
                        let label = if s == 1.0 { "Normal".to_string() } else { format!("{s}x") };
                        if ui.selectable_label((p.state.speed - s).abs() < 0.001, label).clicked() {
                            p.set_speed(s);
                        }
                    }
                    ui.separator();
                    let mut sp = p.state.speed;
                    if ui_util::menu_row(ui, |ui| ui.add(egui::Slider::new(&mut sp, 0.25..=4.0).step_by(0.05).suffix("x"))).changed() {
                        p.set_speed(sp);
                    }
                });
                ui.menu_button(format!("{}  Video", icon::FILM_STRIP), |ui| {
                    menu_heading(ui, "Aspect ratio");
                    for a in Aspect::ALL {
                        if ui.selectable_label(p.aspect == a, a.label()).clicked() {
                            p.set_aspect(a);
                        }
                    }
                    ui.separator();
                    let mut fill = p.fill;
                    if ui_util::menu_row(ui, |ui| ui.add(egui::Checkbox::new(&mut fill, "Fill (zoom to crop)"))).changed() {
                        p.set_fill(fill);
                    }
                    if ui.add(egui::Button::new(format!("{}  Video enhancements…", icon::SLIDERS)).shortcut_text("Ctrl+Shift+V")).clicked() {
                        self.show_adjust = true;
                        ui.close();
                    }
                });
                let p = self.player.as_mut().unwrap();
                ui.menu_button(format!("{}  Audio", icon::SPEAKER_HIGH), |ui| {
                    let mut n = p.normalize;
                    if ui_util::menu_row(ui, |ui| ui.checkbox(&mut n, "Normalize loudness")).on_hover_text("Evens out quiet dialogue and loud scenes").changed() {
                        p.set_normalize(n);
                        self.settings.normalize_audio = n;
                    }
                    delay_row(ui, "Audio delay", p.state.audio_delay, |d| p.set_audio_delay(d));
                });
                let p = self.player.as_mut().unwrap();
                let mut load_sub = false;
                ui.menu_button(format!("{}  Subtitles", icon::SUBTITLES), |ui| {
                    if ui.button(format!("{}  Load subtitle file…", icon::FOLDER_OPEN)).clicked() {
                        load_sub = true;
                    }
                    delay_row(ui, "Subtitle delay", p.state.sub_delay, |d| p.set_sub_delay(d));
                    ui_util::menu_row(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label("Size");
                            if ui.add(egui::Slider::new(&mut self.settings.sub_scale, 0.5..=2.5).step_by(0.05)).changed() {
                                let _ = p.mpv.set_f64("sub-scale", self.settings.sub_scale);
                            }
                        });
                    });
                });
                if load_sub {
                    ui.close();
                    self.open_subtitle_dialog(&ctx);
                    return;
                }
            }
            ui.menu_button(format!("{}  Screenshot", icon::CAMERA), |ui| {
                if ui.add(egui::Button::new("With subtitles").shortcut_text("S")).clicked() {
                    self.screenshot(true);
                    ui.close();
                }
                if ui.add(egui::Button::new("Video only").shortcut_text("Shift+S")).clicked() {
                    self.screenshot(false);
                    ui.close();
                }
                if ui.button("Open screenshot folder").clicked() {
                    let dir = self.settings.screenshot_dir();
                    let _ = std::fs::create_dir_all(&dir);
                    open_in_file_manager(&dir);
                    ui.close();
                }
            });
        }
        ui.separator();
        if ui.add(egui::Button::new(format!("{}  Open file…", icon::FILE)).shortcut_text("Ctrl+O")).clicked() {
            ui.close();
            self.open_file_dialog(&ctx);
            return;
        }
        if ui.add(egui::Button::new(format!("{}  Open folder…", icon::FOLDER_OPEN)).shortcut_text("Ctrl+Shift+O")).clicked() {
            ui.close();
            self.open_folder_dialog(&ctx);
            return;
        }
        if let Some((p, _)) = &self.current {
            if ui.button(format!("{}  Show in file manager", icon::FOLDER)).clicked() {
                if let Some(d) = p.parent() {
                    open_in_file_manager(d);
                }
                ui.close();
            }
        }
        ui.separator();
        if ui.add(egui::Button::new(format!("{}  Settings", icon::GEAR)).shortcut_text("Ctrl+,")).clicked() {
            self.show_settings = true;
            ui.close();
        }
        if ui.add(egui::Button::new(format!("{}  Keyboard shortcuts", icon::KEYBOARD)).shortcut_text("F1")).clicked() {
            self.show_help = true;
            ui.close();
        }
    }

    fn image_info_row(&mut self, ui: &mut Ui, rect: Rect) {
        let ctx = ui.ctx().clone();
        let mut parts: Vec<String> = Vec::new();
        if let Some((w, h, fmt, frames)) = self.images.info().filter(|_| self.current_kind() == Some(Kind::Image)) {
            parts.push(format!("{w} × {h}"));
            parts.push(fmt);
            if frames > 1 {
                parts.push(format!("{frames} frames"));
            }
        } else if let Some(sz) = self.image_size() {
            parts.push(format!("{} × {}", sz.x, sz.y));
        }
        if let Some(img) = self.image_size() {
            let avail = self.media_rect(&ctx).size();
            let pct = self.zoom_state().percent(avail, img, ctx.pixels_per_point());
            parts.push(format!("{pct:.0}%"));
        }
        if let Some((p, _)) = &self.current {
            if let Ok(md) = std::fs::metadata(p) {
                parts.push(media::format_size(md.len()));
            }
        }
        ui.painter().text(rect.center(), Align2::CENTER_CENTER, parts.join("   ·   "), FontId::proportional(13.0), TEXT_DIM);
    }

    fn seek_row(&mut self, ui: &mut Ui, rect: Rect) {
        let Some(player) = self.player.as_ref() else { return };
        let (pos, dur) = (self.seek_drag.unwrap_or(player.state.time_pos), player.state.duration);
        let label_w = 70.0;
        let left = Rect::from_min_size(rect.min, Vec2::new(label_w, rect.height()));
        let right = Rect::from_min_max(Pos2::new(rect.right() - label_w, rect.top()), rect.max);
        let bar = Rect::from_min_max(Pos2::new(left.right() + 6.0, rect.top()), Pos2::new(right.left() - 6.0, rect.bottom()));
        let p = ui.painter();
        p.text(left.left_center(), Align2::LEFT_CENTER, media::format_time(pos), FontId::monospace(12.5), TEXT);
        let right_text = if dur > 0.0 { media::format_time(dur) } else { "--:--".into() };
        p.text(right.right_center(), Align2::RIGHT_CENTER, right_text, FontId::monospace(12.5), TEXT);
        self.seek_bar(ui, bar);
    }

    fn seek_bar(&mut self, ui: &mut Ui, rect: Rect) {
        let id = ui.scope_id().with("seek");
        let resp = ui.interact(rect, id, Sense::click_and_drag());
        let Some(player) = self.player.as_mut() else { return };
        let dur = player.state.duration;
        let hovered = resp.hovered() || resp.dragged();
        let track_h = if hovered { 6.0 } else { 4.0 };
        let track = Rect::from_center_size(rect.center(), Vec2::new(rect.width(), track_h));
        let to_time = |x: f32| ((x - track.left()) / track.width()).clamp(0.0, 1.0) as f64 * dur;
        let p = ui.painter().clone();
        p.rect_filled(track, CornerRadius::same(3), Color32::from_gray(75));
        if dur <= 0.0 {
            return;
        }

        // Dragging & clicking.
        if let Some(pt) = resp.interact_pointer_pos() {
            if resp.dragged() || resp.drag_started() {
                let t = to_time(pt.x);
                if self.seek_drag.is_none_or(|old| (old - t).abs() > 0.05) {
                    player.seek_absolute(t, false);
                }
                self.seek_drag = Some(t);
            }
        }
        if resp.drag_stopped() {
            if let Some(t) = self.seek_drag.take() {
                player.seek_absolute(t, true);
            }
        } else if resp.clicked() {
            if let Some(pt) = resp.interact_pointer_pos() {
                player.seek_absolute(to_time(pt.x), true);
            }
        }

        let pos = self.seek_drag.unwrap_or(player.state.time_pos);
        let frac = (pos / dur).clamp(0.0, 1.0) as f32;
        let filled = Rect::from_min_max(track.min, Pos2::new(track.left() + track.width() * frac, track.bottom()));
        p.rect_filled(filled, CornerRadius::same(3), ACCENT);
        // Chapter markers as small gaps in the track.
        for c in &player.state.chapters {
            if c.time <= 0.5 || c.time >= dur - 0.5 {
                continue;
            }
            let x = track.left() + track.width() * (c.time / dur) as f32;
            p.line_segment([Pos2::new(x, track.top() - 1.0), Pos2::new(x, track.bottom() + 1.0)], Stroke::new(2.0, Color32::from_rgb(20, 20, 20)));
        }
        let knob = Pos2::new(filled.right(), track.center().y);
        if hovered {
            p.circle_filled(knob, 8.0, Color32::from_gray(50));
            p.circle_filled(knob, 5.5, ACCENT);
        } else {
            p.circle_filled(knob, 5.0, ACCENT);
        }

        // Hover preview.
        let Some(hp) = resp.hover_pos().or(if resp.dragged() { resp.interact_pointer_pos() } else { None }) else { return };
        let t = to_time(hp.x);
        let chapter = player.state.chapters.iter().rev().find(|c| c.time <= t).map(|c| c.title.clone());
        let has_video = player.state.has_video();
        let path = self.current.as_ref().map(|(p, _)| p.clone());
        let mut tex = None;
        if has_video {
            if let Some(path) = &path {
                self.previewer.request(path, t);
                tex = self.previewer.texture_for(path).map(|t| (t.id(), t.resolution_vec2()));
            }
        }
        let hx = track.left() + track.width() * (t / dur) as f32;
        p.line_segment([Pos2::new(hx, track.top() - 2.0), Pos2::new(hx, track.bottom() + 2.0)], Stroke::new(1.5, Color32::WHITE));
        let img_size = tex.map(|(_, s)| {
            let scale = (PREVIEW_W as f32 / s.x).min(PREVIEW_H as f32 / s.y).min(1.0) * 0.85;
            s * scale
        });
        let box_w = img_size.map(|s| s.x).unwrap_or(90.0).max(90.0);
        let screen = ui.ctx().content_rect();
        let x = (hx - box_w * 0.5).clamp(screen.left() + 6.0, screen.right() - box_w - 6.0);
        let box_h = img_size.map(|s| s.y + 6.0).unwrap_or(0.0) + 24.0 + if chapter.is_some() { 18.0 } else { 0.0 };
        let pos = Pos2::new(x, rect.top() - box_h - 12.0);
        egui::Area::new(egui::Id::unique("seek-preview"))
            .order(egui::Order::Tooltip)
            .fixed_pos(pos)
            .interactable(false)
            .show(ui.ctx(), |ui| {
                egui::Frame::new()
                    .fill(Color32::from_rgb(32, 32, 32))
                    .stroke(Stroke::new(1.0, Color32::from_gray(70)))
                    .corner_radius(CornerRadius::same(6))
                    .inner_margin(egui::Margin::same(3))
                    .show(ui, |ui| {
                        ui.set_width(box_w);
                        ui.vertical_centered(|ui| {
                            if let (Some((id, _)), Some(sz)) = (tex, img_size) {
                                ui.add(egui::Image::new((id, sz)).corner_radius(CornerRadius::same(4)));
                            }
                            if let Some(c) = &chapter {
                                ui.label(RichText::new(ui_util::truncate(c, 40)).size(12.0).color(TEXT_DIM));
                            }
                            ui.label(RichText::new(media::format_time(t)).monospace().color(TEXT));
                        });
                    });
            });
    }
}

fn menu_heading(ui: &mut Ui, text: &str) {
    ui_util::menu_row(ui, |ui| ui.label(RichText::new(text).strong().color(TEXT_DIM)));
}

fn delay_row(ui: &mut Ui, label: &str, value: f64, mut set: impl FnMut(f64)) {
    ui_util::menu_row(ui, |ui| ui.horizontal(|ui| {
        ui.label(label);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if ui.small_button("+").clicked() {
                set(value + 0.1);
            }
            ui.label(RichText::new(format!("{:+.0} ms", value * 1000.0)).monospace());
            if ui.small_button("−").clicked() {
                set(value - 0.1);
            }
            if value.abs() > 0.0005 && ui.small_button(icon::ARROW_COUNTER_CLOCKWISE).on_hover_text("Reset").clicked() {
                set(0.0);
            }
        });
    }));
}

pub fn open_in_file_manager(dir: &std::path::Path) {
    #[cfg(windows)]
    let _ = std::process::Command::new("explorer").arg(dir).spawn();
    #[cfg(target_os = "macos")]
    let _ = std::process::Command::new("open").arg(dir).spawn();
    #[cfg(all(unix, not(target_os = "macos")))]
    let _ = std::process::Command::new("xdg-open").arg(dir).spawn();
}
