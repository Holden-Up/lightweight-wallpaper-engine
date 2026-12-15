//! The Profiles tab: save the current setup under a name, switch between
//! saved ones, and import or export them as files.

use crate::app::SettingsApp;
use crate::tabs::hint;
use crate::theme::{self, ACCENT, MUTED};
use eframe::egui::{self, Color32, RichText};
use lwe_common::config::Config;
use lwe_common::profile::{self, Import, Profile, Store, check_name, plain};
use lwe_common::script;
use std::time::{Duration, Instant};

/// Re-read the profiles folder this often while the tab is open.
const RESCAN: Duration = Duration::from_secs(2);

/// A question on screen, waiting for an answer.
pub enum Dialog {
    /// Switching to `to` would lose the current setup; `name` to save it as.
    Unsaved {
        to: String,
        name: String,
    },
    Update {
        name: String,
    },
    Delete {
        name: String,
    },
    Rename {
        from: String,
        to: String,
    },
    Import {
        import: Box<Import>,
        name: String,
    },
}

#[derive(Default)]
pub struct ProfilesUi {
    list: Vec<Profile>,
    scanned: Option<Instant>,
    new_name: String,
    pub dialog: Option<Dialog>,
    /// What the last action did, or why it failed.
    message: Option<Result<String, String>>,
}

/// What a row's buttons or a dialog asked for, done after drawing.
enum Action {
    Ask(Dialog),
    Use(String),
    /// Switch, whatever happens to the current setup.
    Apply(String),
    SaveAs(String),
    SaveAndApply {
        save: String,
        to: String,
    },
    Rename {
        from: String,
        to: String,
    },
    Duplicate(String),
    Export(String),
    Delete(String),
    Import,
    FinishImport {
        import: Box<Import>,
        name: String,
    },
}

impl SettingsApp {
    fn store(&self) -> Option<Store> {
        self.path
            .as_ref()
            .map(|p| Store::new(p.with_file_name("profiles")))
    }

    /// The file is loaded and may be written: switching is possible.
    fn can_switch(&self) -> bool {
        self.load_error.is_none()
    }

    fn rescan_profiles(&mut self, force: bool) {
        let ui = &self.profiles;
        if (force || ui.scanned.is_none_or(|t| t.elapsed() >= RESCAN))
            && let Some(s) = self.store()
        {
            self.profiles.list = s.list();
            self.profiles.scanned = Some(Instant::now());
        }
    }

    /// Replace the setup with a profile, keeping this PC's own settings.
    pub fn apply_profile(&mut self, cfg: &Config) {
        self.cfg = profile::apply(cfg, &self.cfg);
        self.selected_widget = None;
        self.drag = None;
    }

    fn run_profile_action(&mut self, action: Action) -> Result<Option<String>, String> {
        let store = self.store().ok_or("can't locate the profiles folder")?;
        let find = |name: &str| {
            let p = store.list().into_iter().find(|p| p.name == name);
            p.ok_or(format!("{name} no longer exists"))?.config
        };
        Ok(match action {
            Action::Ask(dialog) => {
                self.profiles.dialog = Some(dialog);
                None
            }
            Action::Use(name) => {
                // Compare with what's on disk now, not a list from 2 s ago.
                let current = profile::portable(&self.cfg);
                let kept = current == profile::portable(&Config::default())
                    || store
                        .list()
                        .iter()
                        .any(|p| p.config.as_ref() == Ok(&current));
                if !kept {
                    let save_as = store.free_name("My setup");
                    self.profiles.dialog = Some(Dialog::Unsaved {
                        to: name,
                        name: save_as,
                    });
                    return Ok(None);
                }
                self.apply_profile(&find(&name)?);
                Some(format!("Switched to {name}"))
            }
            Action::Apply(name) => {
                self.apply_profile(&find(&name)?);
                Some(format!("Switched to {name}"))
            }
            Action::SaveAs(name) => {
                store.save(&name, &self.cfg)?;
                self.profiles.new_name.clear();
                Some(format!("Saved the current setup as {}", name.trim()))
            }
            Action::SaveAndApply { save, to } => {
                if store.exists(save.trim()) {
                    return Err(format!("You already have a profile called {}", save.trim()));
                }
                let target = find(&to)?;
                store.save(&save, &self.cfg)?;
                self.apply_profile(&target);
                Some(format!("Saved {} and switched to {to}", save.trim()))
            }
            Action::Rename { from, to } => {
                store.rename(&from, &to)?;
                Some(format!("Renamed {from} to {}", to.trim()))
            }
            Action::Duplicate(name) => {
                let copy = store.free_name(&name);
                store.save(&copy, &find(&name)?)?;
                Some(format!("Copied {name} to {copy}"))
            }
            Action::Delete(name) => {
                store.delete(&name)?;
                Some(format!("Deleted {name}"))
            }
            Action::Export(name) => {
                let text = profile::to_toml(&find(&name)?)?;
                let picked = rfd::FileDialog::new()
                    .add_filter("LWE profile", &["toml"])
                    .set_file_name(format!("{name}.toml"))
                    .save_file();
                let Some(path) = picked else { return Ok(None) };
                std::fs::write(&path, text)
                    .map_err(|e| format!("could not write {}: {e}", path.display()))?;
                Some(format!("Exported {name} to {}", path.display()))
            }
            Action::Import => {
                let picked = rfd::FileDialog::new()
                    .add_filter("LWE profile", &["toml"])
                    .pick_file();
                let Some(path) = picked else { return Ok(None) };
                self.open_import(&path)?;
                None
            }
            Action::FinishImport { import, name } => {
                let monitors: Vec<(String, String)> = self
                    .monitors
                    .iter()
                    .map(|m| (m.id.clone(), m.name.clone()))
                    .collect();
                let saved = if store.exists(name.trim()) {
                    Err(format!("You already have a profile called {}", name.trim()))
                } else {
                    store.save(&name, &import.clone().finish(&monitors))
                };
                if let Err(e) = saved {
                    // Keep the answers given so far.
                    self.profiles.dialog = Some(Dialog::Import { import, name });
                    return Err(e);
                }
                Some(format!(
                    "Imported {}. Press Use to switch to it.",
                    name.trim()
                ))
            }
        })
    }

    /// Check a profile file and show what's in it.
    pub fn open_import(&mut self, path: &std::path::Path) -> Result<(), String> {
        let store = self.store().ok_or("can't locate the profiles folder")?;
        let dirs = script::widget_dirs();
        let import = profile::inspect(path, |id| script::find(&dirs, id).is_ok())
            .map_err(|e| format!("Can't import {}: {}", path.display(), plain(&e)))?;
        self.profiles.dialog = Some(Dialog::Import {
            name: store.free_name(&import.name),
            import: Box::new(import),
        });
        Ok(())
    }
}

/// "2 widgets · 1 monitor with its own layout"
fn summary(cfg: &Config) -> String {
    let widgets: usize = std::iter::once(&cfg.default)
        .chain(cfg.monitors.values())
        .map(|m| m.widgets.len())
        .sum();
    let own = cfg.monitors.len();
    let s = |n: usize| if n == 1 { "" } else { "s" };
    let mut text = format!("{widgets} widget{}", s(widgets));
    if own > 0 {
        text += &format!(" · {own} monitor layout{}", s(own));
    }
    text
}

pub fn profiles_tab(app: &mut SettingsApp, ui: &mut egui::Ui) {
    app.rescan_profiles(false);
    let mut action = None;
    let can_switch = app.can_switch();
    let current = profile::portable(&app.cfg);

    ui.add_space(6.0);
    hint(
        ui,
        "A profile keeps your backgrounds, widgets and performance settings under a name.\nSaved profiles don't change while you edit: press Update to store the current setup in one.",
    );
    ui.add_space(6.0);
    theme::card(ui, "Save the current setup", |ui| {
        ui.horizontal(|ui| {
            let edit = ui.add(
                egui::TextEdit::singleline(&mut app.profiles.new_name)
                    .hint_text("Profile name, e.g. Work")
                    .desired_width(260.0),
            );
            let name = app.profiles.new_name.clone();
            let checked = check_name(&name);
            let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            let save = ui.add_enabled(checked.is_ok(), egui::Button::new("Save as profile"));
            if (save.clicked() || enter)
                && let Ok(name) = checked
            {
                let same = |p: &&Profile| p.name.to_lowercase() == name.to_lowercase();
                match app.profiles.list.iter().find(same) {
                    Some(p) => {
                        let name = p.name.clone();
                        action = Some(Action::Ask(Dialog::Update { name }));
                    }
                    None => action = Some(Action::SaveAs(name.to_string())),
                }
            }
            if let Err(e) = checked
                && !name.trim().is_empty()
            {
                ui.label(RichText::new(e).color(Color32::LIGHT_RED));
            }
        });
    });
    ui.add_space(8.0);

    theme::card(ui, "Your profiles", |ui| {
        if app.profiles.list.is_empty() {
            hint(ui, "None yet. Save the current setup above, or import one.");
        } else {
            theme::list(ui, |ui| {
                for (i, p) in app.profiles.list.iter().enumerate() {
                    let in_use = p.config.as_ref() == Ok(&current);
                    theme::list_row(ui, i, in_use, 34.0, |ui| {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if let Some(a) = row_buttons(ui, p, in_use, can_switch) {
                                action = Some(a);
                            }
                            ui.with_layout(
                                egui::Layout::left_to_right(egui::Align::Center),
                                |ui| {
                                    let name = RichText::new(&p.name).strong().size(14.0);
                                    theme::row_text(ui, name);
                                    let about = match &p.config {
                                        Ok(_) if in_use => RichText::new("✓ in use").color(ACCENT),
                                        Ok(c) => RichText::new(summary(c)).color(MUTED),
                                        Err(e) => RichText::new(format!("⚠ {e}"))
                                            .color(Color32::LIGHT_RED),
                                    };
                                    theme::row_text(ui, about.small());
                                },
                            );
                        });
                    });
                }
            });
        }
        ui.add_space(6.0);
        if ui.button("Import a profile…").clicked() {
            action = Some(Action::Import);
        }
        hint(
            ui,
            "Exported files hold settings only. Pictures and custom widgets have to be copied separately.\nThey include the full paths of your pictures and apps, which can contain your Windows user name.",
        );
    });
    if !can_switch {
        ui.add_space(6.0);
        ui.label(
            RichText::new("Fix or replace config.toml (see above) before switching profiles.")
                .color(Color32::LIGHT_RED),
        );
    }
    match &app.profiles.message {
        Some(Ok(m)) => {
            ui.add_space(6.0);
            ui.label(RichText::new(format!("✓ {m}")).color(ACCENT));
        }
        Some(Err(e)) => {
            ui.add_space(6.0);
            ui.label(RichText::new(format!("⚠ {e}")).color(Color32::LIGHT_RED));
        }
        None => {}
    }

    let action = dialog(app, ui.ctx()).or(action);
    if let Some(a) = action {
        match app.run_profile_action(a) {
            Ok(None) => app.profiles.message = None,
            Ok(Some(m)) => app.profiles.message = Some(Ok(m)),
            Err(e) => app.profiles.message = Some(Err(e)),
        }
        app.rescan_profiles(true);
        ui.ctx().request_repaint();
    }
}

/// Drawn right to left.
fn row_buttons(ui: &mut egui::Ui, p: &Profile, in_use: bool, can_switch: bool) -> Option<Action> {
    let mut action = None;
    let name = || p.name.clone();
    if ui.button("Delete").clicked() {
        action = Some(Action::Ask(Dialog::Delete { name: name() }));
    }
    let ok = p.config.is_ok();
    if ui
        .add_enabled(ok, egui::Button::new("Export…"))
        .on_hover_text("Save it as a file you can open on another PC")
        .clicked()
    {
        action = Some(Action::Export(name()));
    }
    if ui.add_enabled(ok, egui::Button::new("Copy")).clicked() {
        action = Some(Action::Duplicate(name()));
    }
    if ui.button("Rename").clicked() {
        action = Some(Action::Ask(Dialog::Rename {
            from: name(),
            to: name(),
        }));
    }
    if ui
        .add_enabled(!in_use, egui::Button::new("Update"))
        .on_hover_text("Store the current setup in this profile")
        .clicked()
    {
        action = Some(Action::Ask(Dialog::Update { name: name() }));
    }
    if ui
        .add_enabled(ok && !in_use && can_switch, egui::Button::new("Use"))
        .on_hover_text("Switch to this profile")
        .clicked()
    {
        action = Some(Action::Use(name()));
    }
    action
}

/// Show the open dialog, if any. Returns what to do once it's answered.
fn dialog(app: &mut SettingsApp, ctx: &egui::Context) -> Option<Action> {
    let mut d = app.profiles.dialog.take()?;
    let mut action = None;
    let taken = match &d {
        Dialog::Unsaved { name, .. } | Dialog::Import { name, .. } => {
            let name = name.trim().to_lowercase();
            let list = &app.profiles.list;
            list.iter().any(|p| p.name.to_lowercase() == name)
        }
        _ => false,
    };
    let modal = egui::Modal::new(egui::Id::unique("profile_dialog"))
        .frame(theme::dialog_frame(ctx))
        .show(ctx, |ui| {
            ui.set_width(460.0);
            match &mut d {
                Dialog::Unsaved { to, name } => {
                    ui.heading("Keep the current setup?");
                    ui.label(format!(
                        "It isn't saved in any profile, so switching to {to} would lose it."
                    ));
                    ui.add_space(6.0);
                    name_field(ui, name, taken);
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if ok_button(ui, "Save it and switch", name, taken) {
                            action = Some(Action::SaveAndApply {
                                save: name.clone(),
                                to: to.clone(),
                            });
                        }
                        if ui.button("Switch without saving").clicked() {
                            action = Some(Action::Apply(to.clone()));
                        }
                        ui.button("Cancel").clicked()
                    })
                    .inner
                }
                Dialog::Update { name } => {
                    ui.heading(format!("Replace {name}?"));
                    ui.label("The current setup takes the place of what this profile has now.");
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if ui.button("Replace").clicked() {
                            action = Some(Action::SaveAs(name.clone()));
                        }
                        ui.button("Cancel").clicked()
                    })
                    .inner
                }
                Dialog::Delete { name } => {
                    ui.heading(format!("Delete {name}?"));
                    ui.label("Your current setup doesn't change.");
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if ui.button("Delete").clicked() {
                            action = Some(Action::Delete(name.clone()));
                        }
                        ui.button("Cancel").clicked()
                    })
                    .inner
                }
                Dialog::Rename { from, to } => {
                    ui.heading(format!("Rename {from}"));
                    name_field(ui, to, false);
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if ok_button(ui, "Rename", to, false) {
                            action = Some(Action::Rename {
                                from: from.clone(),
                                to: to.clone(),
                            });
                        }
                        ui.button("Cancel").clicked()
                    })
                    .inner
                }
                Dialog::Import { import, name } => {
                    import_review(ui, import, name, taken, &mut action)
                }
            }
        });
    let cancelled = modal.inner || modal.should_close();
    if action.is_none() && !cancelled {
        app.profiles.dialog = Some(d);
    }
    action
}

/// `taken`: another profile has this name already.
fn name_field(ui: &mut egui::Ui, name: &mut String, taken: bool) {
    ui.horizontal(|ui| {
        ui.label("Name");
        ui.add(egui::TextEdit::singleline(name).desired_width(280.0));
    });
    let problem = match check_name(name) {
        Err(e) => e,
        Ok(_) if taken => "You already have a profile with this name",
        Ok(_) => return,
    };
    ui.label(RichText::new(problem).color(Color32::LIGHT_RED));
}

fn ok_button(ui: &mut egui::Ui, text: &str, name: &str, taken: bool) -> bool {
    ui.add_enabled(check_name(name).is_ok() && !taken, egui::Button::new(text))
        .clicked()
}

/// What an imported file contains and what's wrong with it. Returns true if cancelled.
fn import_review(
    ui: &mut egui::Ui,
    import: &mut Import,
    name: &mut String,
    taken: bool,
    action: &mut Option<Action>,
) -> bool {
    ui.heading("Import a profile");
    name_field(ui, name, taken);
    egui::ScrollArea::vertical()
        .max_height(360.0)
        .show(ui, |ui| {
            if !import.apps.is_empty() {
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("App shortcuts").strong());
                    let all = import.apps.iter().all(|a| a.allowed);
                    if ui.small_button(if all { "None" } else { "All" }).clicked() {
                        import.apps.iter_mut().for_each(|a| a.allowed = !all);
                    }
                });
                hint(ui, "Clicking one on your desktop runs what's shown under its name. Tick only the ones you trust.");
                theme::list(ui, |ui| {
                    for (i, a) in import.apps.iter_mut().enumerate() {
                        // The whole target, wrapped: its end is what decides
                        // which program runs.
                        theme::list_entry(ui, i, |ui| {
                            let name: String = plain(&a.name).chars().take(60).collect();
                            ui.checkbox(&mut a.allowed, name);
                            let target = RichText::new(plain(&a.target)).small().color(MUTED);
                            ui.add(egui::Label::new(target).wrap());
                        });
                    }
                });
            }
            for (title, items) in [
                ("Removed: not a file, app or web link on this PC", &import.removed),
                ("Pictures or folders that aren't on this PC", &import.missing_files),
                ("Custom widgets you don't have", &import.missing_widgets),
            ] {
                if !items.is_empty() {
                    ui.add_space(8.0);
                    ui.label(RichText::new(title).strong());
                    for i in items {
                        ui.label(RichText::new(plain(i)).small().color(MUTED));
                    }
                }
            }
        });
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        if ok_button(ui, "Add to my profiles", name, taken) {
            *action = Some(Action::FinishImport {
                import: Box::new(import.clone()),
                name: name.clone(),
            });
        }
        ui.button("Cancel").clicked()
    })
    .inner
}
