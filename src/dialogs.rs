//! Floating windows: video enhancements, properties, settings, shortcuts.

use egui::{Align, Layout, RichText, Ui};
use egui_phosphor::regular as icon;

use crate::app::{App, file_name};
use crate::media::{self, Kind};
use crate::ui_util::{self, ACCENT, TEXT_DIM};

pub const SHORTCUTS: &[(&str, &str)] = &[
    ("Space / K", "Play / pause"),
    ("Left / Right", "Seek 5 s (images: previous / next)"),
    ("Shift+Left / Right", "Seek 1 s"),
    ("Ctrl+Left / Right", "Back 10 s / forward 30 s"),
    ("Home", "Jump to start"),
    (", / .", "Previous / next frame"),
    ("Up / Down, mouse wheel", "Volume"),
    ("M", "Mute"),
    ("[ / ]  ·  Backspace", "Speed −/+ 0.1  ·  reset speed"),
    ("PageUp / PageDown, P / N", "Previous / next file"),
    ("Shift+PageUp / PageDown", "Previous / next chapter"),
    ("V / B", "Next subtitle / audio track"),
    ("Z / X", "Subtitle delay −/+ 100 ms"),
    ("Shift+Z / Shift+X", "Audio delay −/+ 100 ms"),
    ("A", "Cycle aspect ratio"),
    ("Ctrl+Shift+Z", "Fill (zoom to crop)"),
    ("Ctrl+Shift+V", "Video enhancements"),
    ("S / Shift+S", "Screenshot with / without subtitles"),
    ("F / F11 / Enter / double-click", "Fullscreen"),
    ("Esc", "Close dialogs / exit fullscreen"),
    ("G / Tab / right-click", "Folder gallery"),
    ("+ / − / 0 / 1, wheel, drag", "Image zoom in / out / fit / 100%, pan"),
    ("Ctrl+I", "Properties"),
    ("Ctrl+O / Ctrl+Shift+O", "Open file / folder"),
    ("Ctrl+,", "Settings"),
    ("F1", "This list"),
];

impl App {
    pub(crate) fn dialogs(&mut self, ctx: &egui::Context) {
        if self.show_adjust {
            self.adjust_window(ctx);
        }
        if self.show_props {
            self.props_window(ctx);
        }
        if self.show_settings {
            self.settings_window(ctx);
        }
        if self.install_offer.is_some() {
            self.install_window(ctx);
        }
        if self.confirm_uninstall {
            self.uninstall_window(ctx);
        }
        if self.show_help {
            let mut open = true;
            egui::Window::new(format!("{}  Keyboard shortcuts", icon::KEYBOARD))
                .open(&mut open)
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    egui::ScrollArea::vertical().max_height(ctx.content_rect().height() - 120.0).show(ui, |ui| {
                        egui::Grid::new("shortcuts").num_columns(2).spacing([24.0, 6.0]).striped(true).show(ui, |ui| {
                            for (k, d) in SHORTCUTS {
                                ui.label(RichText::new(*k).monospace().color(ACCENT));
                                ui.label(*d);
                                ui.end_row();
                            }
                        });
                    });
                });
            self.show_help = open;
        }
    }

    fn install_window(&mut self, ctx: &egui::Context) {
        use crate::install::{self, Offer};
        let Some(offer) = self.install_offer.clone() else { return };
        let update = matches!(offer, Offer::Update(_));
        let title = if update { "Update BMPlayer" } else { "Install BMPlayer" };
        let mut action: Option<u8> = None; // 0 = install, 1 = not now, 2 = never / skip
        egui::Window::new(format!("{}  {title}", icon::DOWNLOAD_SIMPLE))
            .collapsible(false)
            .resizable(false)
            .default_width(440.0)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.set_max_width(440.0);
                match &offer {
                    Offer::Install => {
                        ui.label("BMPlayer is running from a downloaded folder. Install it for your account? No administrator rights are needed.");
                        ui.add_space(4.0);
                        if let Some(d) = install::install_dir() {
                            ui.label(RichText::new(d.display().to_string()).small().color(TEXT_DIM));
                        }
                        ui.add_space(6.0);
                        let o = &mut self.install_opts;
                        ui.checkbox(&mut o.start_menu, "Start menu shortcut");
                        ui.checkbox(&mut o.desktop, "Desktop shortcut");
                        ui.checkbox(&mut o.open_with, "Add to \"Open with\" for media files");
                        ui.add_enabled_ui(install::thumbs_available(), |ui| {
                            ui.checkbox(&mut o.explorer_thumbs, "Show video frames as thumbnails in Explorer");
                        });
                        ui.label(
                            RichText::new("Uninstall any time from Settings → Apps, or from BMPlayer's settings.")
                                .small()
                                .color(TEXT_DIM),
                        );
                    }
                    Offer::Update(old) => {
                        ui.label("An older BMPlayer is installed. Replace it with this version? Your settings are kept.");
                        ui.add_space(4.0);
                        egui::Grid::new("upd").num_columns(2).show(ui, |ui| {
                            ui.label(RichText::new("Installed").color(TEXT_DIM));
                            ui.label(old);
                            ui.end_row();
                            ui.label(RichText::new("This version").color(TEXT_DIM));
                            ui.label(install::build_label());
                            ui.end_row();
                        });
                    }
                }
                if let Some(e) = &self.install_error {
                    ui.add_space(4.0);
                    ui.label(RichText::new(e).color(egui::Color32::from_rgb(255, 110, 110)));
                }
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    let main = egui::Button::new(RichText::new(if update { "Update" } else { "Install" }).color(egui::Color32::BLACK))
                        .fill(ACCENT);
                    if ui.add(main).clicked() {
                        action = Some(0);
                    }
                    if ui.button("Not now").clicked() {
                        action = Some(1);
                    }
                    if ui.button(if update { "Skip this version" } else { "Don't ask again" }).clicked() {
                        action = Some(2);
                    }
                });
            });
        match action {
            Some(0) => match install::install(&self.install_opts, update) {
                Ok(exe) => {
                    let paths: Vec<_> = self.current.iter().map(|(p, _)| p.clone()).collect();
                    match install::relaunch(&exe, &paths) {
                        Ok(()) => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
                        Err(e) => self.install_error = Some(format!("Installed, but could not start it: {e}")),
                    }
                    self.install_offer = None;
                }
                Err(e) => self.install_error = Some(format!("Installation failed: {e}")),
            },
            Some(1) => self.install_offer = None,
            Some(2) => {
                if update {
                    self.settings.skip_update_build = install::BUILD_TIME;
                } else {
                    self.settings.never_offer_install = true;
                }
                self.install_offer = None;
            }
            _ => {}
        }
    }

    fn uninstall_window(&mut self, ctx: &egui::Context) {
        let mut close = false;
        egui::Window::new("Uninstall BMPlayer")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.label("Remove BMPlayer, its shortcuts, file associations and Explorer previews? Settings are kept.");
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.button("Uninstall").clicked() {
                        match crate::install::start_uninstall() {
                            Ok(()) => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
                            Err(e) => self.settings_msg = Some(format!("Failed: {e}")),
                        }
                        close = true;
                    }
                    if ui.button("Cancel").clicked() {
                        close = true;
                    }
                });
            });
        if close {
            self.confirm_uninstall = false;
        }
    }

    fn adjust_window(&mut self, ctx: &egui::Context) {
        let mut open = true;
        let Some(player) = self.player.as_mut() else {
            self.show_adjust = false;
            return;
        };
        let rect = ctx.content_rect();
        egui::Window::new("Video enhancements")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_pos([rect.right() - 380.0, rect.bottom() - crate::app::CONTROLS_H - 330.0])
            .default_width(340.0)
            .show(ctx, |ui| {
                let mut a = player.adjustments;
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Adjust the picture").color(TEXT_DIM));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui_util::toggle(ui, &mut a.enabled);
                        ui.label(if a.enabled { "On" } else { "Off" });
                    });
                });
                ui.add_space(4.0);
                ui.add_enabled_ui(a.enabled, |ui| {
                    for (label, v) in [
                        ("Brightness", &mut a.brightness),
                        ("Contrast", &mut a.contrast),
                        ("Saturation", &mut a.saturation),
                        ("Hue", &mut a.hue),
                        ("Gamma", &mut a.gamma),
                    ] {
                        ui.label(label);
                        ui.spacing_mut().slider_width = 270.0;
                        ui.add(egui::Slider::new(v, -100..=100).trailing_fill(true));
                    }
                });
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui.add_enabled(!a.is_neutral(), egui::Button::new("Reset")).clicked() {
                        a = crate::player::Adjustments { enabled: a.enabled, ..Default::default() };
                    }
                    ui.label(RichText::new("Kept for all files until you close the app").small().color(TEXT_DIM));
                });
                if a != player.adjustments {
                    player.adjustments = a;
                    player.apply_adjustments();
                }
            });
        self.show_adjust = open;
    }

    fn props_window(&mut self, ctx: &egui::Context) {
        let mut open = true;
        let Some((path, kind)) = self.current.clone() else {
            self.show_props = false;
            return;
        };
        let mut rows: Vec<(String, String)> = Vec::new();
        rows.push(("Name".into(), file_name(&path)));
        rows.push(("Folder".into(), path.parent().map(|p| p.display().to_string()).unwrap_or_default()));
        if let Ok(md) = std::fs::metadata(&path) {
            rows.push(("Size".into(), format!("{} ({} bytes)", media::format_size(md.len()), md.len())));
            rows.push(("Modified".into(), media::format_date(md.modified().ok())));
        }
        rows.push(("Type".into(), kind.label().to_string()));
        match kind {
            Kind::Image => {
                if let Some((w, h, fmt, frames)) = self.images.info() {
                    rows.push(("Dimensions".into(), format!("{w} × {h} pixels")));
                    rows.push(("Megapixels".into(), format!("{:.1} MP", (w as f64 * h as f64) / 1e6)));
                    rows.push(("Format".into(), fmt));
                    if frames > 1 {
                        rows.push(("Frames".into(), frames.to_string()));
                    }
                }
            }
            _ => {
                if let Some(p) = self.player.as_ref() {
                    rows.extend(p.file_info());
                    let subs = p.state.tracks_of(crate::player::TrackType::Sub).count();
                    let audio = p.state.tracks_of(crate::player::TrackType::Audio).count();
                    rows.push(("Tracks".into(), format!("{audio} audio, {subs} subtitle")));
                    if !p.state.chapters.is_empty() {
                        rows.push(("Chapters".into(), p.state.chapters.len().to_string()));
                    }
                }
            }
        }
        egui::Window::new(format!("{}  Properties", icon::INFO))
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_width(480.0)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                egui::Grid::new("props").num_columns(2).spacing([18.0, 6.0]).striped(true).show(ui, |ui| {
                    for (k, v) in &rows {
                        ui.label(RichText::new(k).color(TEXT_DIM));
                        ui.add(egui::Label::new(v).wrap());
                        ui.end_row();
                    }
                });
                ui.add_space(6.0);
                if ui.button("Copy path").clicked() {
                    ui.ctx().copy_text(path.display().to_string());
                }
            });
        self.show_props = open;
    }

    fn settings_window(&mut self, ctx: &egui::Context) {
        let mut open = true;
        let before = self.settings.clone();
        egui::Window::new(format!("{}  Settings", icon::GEAR))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(460.0)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().max_height(ctx.content_rect().height() - 140.0).show(ui, |ui| {
                    self.settings_contents(ui);
                });
            });
        self.show_settings = open;
        if self.settings != before {
            let s = self.settings.clone();
            if let Some(p) = self.player.as_mut() {
                if s.normalize_audio != before.normalize_audio {
                    p.set_normalize(s.normalize_audio);
                }
                p.apply_settings(&s);
            }
        }
    }

    fn settings_contents(&mut self, ui: &mut Ui) {
        let s = &mut self.settings;
        section(ui, "Playback");
        ui.checkbox(&mut s.autoplay_next, "Play the next video in the folder when one ends");
        ui.checkbox(&mut s.hwdec, "Hardware decoding (GPU)").on_hover_text("Uses the graphics card for HEVC/AV1/H.264. Turn off if you see glitches.");
        ui.checkbox(&mut s.normalize_audio, "Normalize loudness");
        ui.horizontal(|ui| {
            ui.label("Skip buttons:");
            ui.add(egui::DragValue::new(&mut s.seek_back).range(1.0..=120.0).suffix(" s back"));
            ui.add(egui::DragValue::new(&mut s.seek_forward).range(1.0..=300.0).suffix(" s forward"));
        });
        ui.horizontal(|ui| {
            ui.label("Arrow keys seek:");
            ui.add(egui::DragValue::new(&mut s.seek_short).range(1.0..=60.0).suffix(" s"));
        });

        section(ui, "Subtitles & languages");
        ui.checkbox(&mut s.sub_auto_load, "Load matching subtitle files automatically");
        ui.horizontal(|ui| {
            ui.label("Preferred audio languages:");
            ui.add(egui::TextEdit::singleline(&mut s.audio_langs).hint_text("e.g. jpn,ja").desired_width(140.0));
        });
        ui.horizontal(|ui| {
            ui.label("Preferred subtitle languages:");
            ui.add(egui::TextEdit::singleline(&mut s.sub_langs).hint_text("e.g. eng,en,ger,de").desired_width(140.0));
        });
        ui.horizontal(|ui| {
            ui.label("Subtitle size:");
            ui.add(egui::Slider::new(&mut s.sub_scale, 0.5..=2.5).step_by(0.05));
        });

        section(ui, "Screenshots");
        ui.horizontal(|ui| {
            ui.label("Folder:");
            let dir = s.screenshot_dir();
            ui.label(RichText::new(ui_util::truncate(&dir.display().to_string(), 42)).color(TEXT_DIM)).on_hover_text(dir.display().to_string());
        });
        ui.horizontal(|ui| {
            if ui.button("Change…").clicked() {
                if let Some(d) = rfd::FileDialog::new().set_directory(s.screenshot_dir()).pick_folder() {
                    s.screenshot_dir = Some(d);
                }
            }
            if s.screenshot_dir.is_some() && ui.button("Use default").clicked() {
                s.screenshot_dir = None;
            }
            ui.label("Format:");
            egui::ComboBox::from_id_salt("shot-fmt").selected_text(s.screenshot_format.to_uppercase()).show_ui(ui, |ui| {
                for f in ["png", "jpg", "webp"] {
                    ui.selectable_value(&mut s.screenshot_format, f.to_string(), f.to_uppercase());
                }
            });
        });

        section(ui, "System");
        ui.checkbox(&mut s.single_instance, "Open files in the running window (single instance)");
        ui.checkbox(&mut s.media_keys, "Media keys and system media controls (applies after restart)");
        ui.horizontal(|ui| {
            if ui.button(format!("{}  Add to \"Open with\"", icon::CHECK)).clicked() {
                self.settings_msg = Some(match crate::platform::register_file_types() {
                    Ok(m) => m,
                    Err(e) => format!("Failed: {e}"),
                });
            }
            if ui.button("Remove").clicked() {
                self.settings_msg = Some(match crate::platform::unregister_file_types() {
                    Ok(m) => m,
                    Err(e) => format!("Failed: {e}"),
                });
            }
            if cfg!(windows) && ui.button("Default apps…").clicked() {
                crate::platform::open_default_apps();
            }
        });
        if cfg!(windows) {
            ui.add_space(4.0);
            match crate::install::installed() {
                Some((dir, label)) => {
                    ui.label(RichText::new(format!("Installed: {label} in {}", dir.display())).small().color(TEXT_DIM));
                    ui.horizontal(|ui| {
                        if !crate::install::is_installed_copy() && ui.button("Update installed copy…").clicked() {
                            self.install_offer = Some(crate::install::Offer::Update(label.clone()));
                            self.install_error = None;
                        }
                        if ui.button("Uninstall…").clicked() {
                            self.confirm_uninstall = true;
                        }
                    });
                }
                None => {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Not installed").small().color(TEXT_DIM));
                        if ui.button(format!("{}  Install…", icon::DOWNLOAD_SIMPLE)).clicked() {
                            self.install_offer = Some(crate::install::Offer::Install);
                            self.install_error = None;
                        }
                    });
                }
            }
            let mut thumbs = crate::install::thumbs_registered();
            let resp = ui.add_enabled(
                crate::install::thumbs_available(),
                egui::Checkbox::new(&mut thumbs, "Show video frames as thumbnails in Explorer"),
            );
            if resp.changed() {
                self.settings_msg = Some(match crate::install::set_thumbs(thumbs) {
                    Ok(m) => m,
                    Err(e) => format!("Failed: {e}"),
                });
            }
        }
        if let Some(m) = &self.settings_msg {
            ui.label(RichText::new(m).small().color(TEXT_DIM));
        }

        section(ui, "About");
        let mpv = crate::mpv::api().map(|a| format!("libmpv client API {}", a.version_string())).unwrap_or_else(|e| e);
        ui.label(RichText::new(format!("BMPlayer {}  ·  {}", crate::install::build_label(), mpv)).small().color(TEXT_DIM));
        ui.label(RichText::new("No playback history is stored. Only these settings are saved.").small().color(TEXT_DIM));
    }
}

fn section(ui: &mut Ui, title: &str) {
    ui.add_space(8.0);
    ui.label(RichText::new(title).strong().color(ACCENT));
    ui.separator();
}
