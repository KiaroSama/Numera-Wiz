//! Search and edit the same retained keymap document accepted by the owner.
use super::*;

#[derive(Default)]
pub(super) struct ShortcutEditor {
    filter: String,
    choice: Option<Choice>,
    error: Option<String>,
}

struct Choice {
    action: EditKey,
    chord: Chord,
}

enum EditBinding {
    Override(Option<Chord>),
    Restore,
}

impl ShortcutEditor {
    pub(super) fn reset_choice(&mut self) {
        self.choice = None;
        self.error = None;
    }
}

impl ProjectShortcuts {
    pub(super) fn draft_keymap(&self) -> nw_domain::Result<Keymap> {
        let keymap = nw_domain::commands::decode_json(self.draft.as_bytes())
            .and_then(nw_domain::commands::parse::<Keymap>)?;
        keymap.validate()?;
        Ok(keymap)
    }

    pub(super) fn has_draft_changes(&self) -> bool {
        self.view
            .as_ref()
            .is_some_and(|view| self.draft_keymap().is_ok_and(|draft| draft != view.keymap))
    }

    fn choose_binding(&mut self, keymap: &Keymap, action: EditKey) {
        let default = shortcuts::DEFAULTS
            .iter()
            .find(|row| row.action == action)
            .expect("Every action has a default");
        self.editor.choice = Some(Choice {
            action,
            chord: keymap.binding(action).0.unwrap_or(default.chord),
        });
        self.editor.error = None;
    }

    fn set_draft(&mut self, keymap: &Keymap) -> nw_domain::Result<()> {
        keymap.validate()?;
        self.draft = serde_json::to_string_pretty(keymap)
            .map_err(|error| nw_domain::projects::invalid(error.to_string()))?;
        self.editor.error = None;
        Ok(())
    }

    fn edit_binding(&mut self, action: EditKey, edit: EditBinding) -> nw_domain::Result<()> {
        let mut keymap = self.draft_keymap()?;
        match edit {
            EditBinding::Restore => keymap.overrides.retain(|row| row.action != action),
            EditBinding::Override(chord) => {
                if let Some(row) = keymap.overrides.iter_mut().find(|row| row.action == action) {
                    row.chord = chord;
                } else {
                    keymap.overrides.push(shortcuts::Override { action, chord });
                }
            }
        }
        self.set_draft(&keymap)?;
        self.choose_binding(&keymap, action);
        Ok(())
    }

    pub(super) fn show_bindings(&mut self, ui: &mut egui::Ui, idle: bool) {
        match &self.retained {
            RetainedKeymap::Reading(_) => {
                ui.small("Loading saved shortcuts…");
            }
            RetainedKeymap::Unavailable(message) => {
                ui.small(message);
            }
            _ => {}
        }
        ui.label("Find a shortcut");
        ui.add(
            egui::TextEdit::singleline(&mut self.editor.filter)
                .hint_text("Action, command or key")
                .char_limit(128),
        );

        let draft = self.view.as_ref().map(|_| self.draft_keymap());
        if let Some(Err(error)) = &draft {
            ui.colored_label(ui.visuals().error_fg_color, &error.message);
        }
        let saved = self
            .view
            .as_ref()
            .map_or_else(Keymap::default, |view| view.keymap.clone());
        let editable = idle && draft.as_ref().is_some_and(Result::is_ok);
        let view = shortcuts::View::new(Revision(0), draft.and_then(Result::ok).unwrap_or(saved));
        self.binding_list(ui, &view);
        if let Some(choice) = &mut self.editor.choice {
            ui.add_enabled_ui(editable, |ui| {
                ui.label(
                    shortcuts::DEFAULTS
                        .iter()
                        .find(|row| row.action == choice.action)
                        .expect("Selected action has a label")
                        .label,
                );
                egui::ComboBox::from_id_salt("shortcut-editor-key")
                    .selected_text(format!("{:?}", choice.chord.key))
                    .show_ui(ui, |ui| {
                        for &key in SHORTCUT_KEYS {
                            ui.selectable_value(&mut choice.chord.key, key, format!("{key:?}"));
                        }
                    });
                ui.horizontal_wrapped(|ui| {
                    ui.checkbox(&mut choice.chord.command, "Ctrl/Command");
                    ui.checkbox(&mut choice.chord.alt, "Alt");
                    ui.checkbox(&mut choice.chord.shift, "Shift");
                });
            });
            let action = choice.action;
            let chord = choice.chord;
            let edit = ui
                .add_enabled_ui(editable, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        if ui.button("Assign shortcut").clicked() {
                            Some(EditBinding::Override(Some(chord)))
                        } else if ui.button("Unassign").clicked() {
                            Some(EditBinding::Override(None))
                        } else if ui.button("Restore this default").clicked() {
                            Some(EditBinding::Restore)
                        } else {
                            None
                        }
                    })
                    .inner
                })
                .inner;
            if let Some(edit) = edit
                && let Err(error) = self.edit_binding(action, edit)
            {
                self.editor.error = Some(error.message);
            }
        }
        if let Some(error) = &self.editor.error {
            ui.colored_label(ui.visuals().error_fg_color, error);
        }
        if self.view.is_some() {
            self.advanced_editor(ui, idle);
        }
    }

    fn binding_list(&mut self, ui: &mut egui::Ui, view: &shortcuts::View) {
        let filter = self.editor.filter.trim().to_lowercase();
        egui::ScrollArea::vertical()
            .max_height(225.0)
            .show(ui, |ui| {
                let mut last_scope = None;
                for row in &view.effective {
                    let label = row.chord.map_or_else(|| "Unassigned".into(), Chord::label);
                    let alternative = row.browser_alternative.map(Chord::label);
                    if !matches_search(row, &label, alternative.as_deref(), &filter) {
                        continue;
                    }
                    if last_scope != Some(row.scope) {
                        ui.strong(format!("{:?}", row.scope));
                        last_scope = Some(row.scope);
                    }
                    ui.horizontal_wrapped(|ui| {
                        let selected = self
                            .editor
                            .choice
                            .as_ref()
                            .is_some_and(|choice| choice.action == row.action);
                        if ui.selectable_label(selected, &row.label).clicked() {
                            self.choose_binding(&view.keymap, row.action);
                        }
                        ui.monospace(label);
                        if let Some(alternative) = &alternative {
                            ui.small(format!("Browser alternative {alternative}"));
                        }
                    });
                }
                if last_scope.is_none() {
                    ui.small("No matching shortcuts.");
                }
            });
    }

    fn advanced_editor(&mut self, ui: &mut egui::Ui, idle: bool) {
        if ui
            .add_enabled(idle, egui::Button::new("Restore all defaults in draft"))
            .clicked()
        {
            match self.set_draft(&Keymap::default()) {
                Ok(()) => self.editor.reset_choice(),
                Err(error) => self.editor.error = Some(error.message),
            }
        }
        ui.collapsing("Keymap JSON", |ui| {
            if ui
                .add_enabled(
                    idle,
                    egui::TextEdit::multiline(&mut self.draft)
                        .code_editor()
                        .desired_rows(8)
                        .char_limit(16 * 1024),
                )
                .changed()
            {
                self.editor.reset_choice();
            }
            if ui.button("Copy keymap JSON").clicked() {
                ui.ctx().copy_text(self.draft.clone());
            }
        });
    }
}

fn matches_search(
    row: &shortcuts::Binding,
    key: &str,
    alternative: Option<&str>,
    filter: &str,
) -> bool {
    filter.is_empty()
        || row.label.to_lowercase().contains(filter)
        || row
            .canonical_command
            .as_deref()
            .is_some_and(|command| command.contains(filter))
        || key.to_lowercase().contains(filter)
        || alternative.is_some_and(|key| key.to_lowercase().contains(filter))
}

#[cfg(test)]
impl WizApp {
    pub(in crate::projects) fn exercise_shortcut_editor(&mut self, ctx: &egui::Context) -> Value {
        let settings = &mut self.projects.shortcuts;
        let default = shortcuts::View::new(Revision(7), Keymap::default());
        settings.accept(json!(default), None, false).unwrap();
        let split = default
            .effective
            .iter()
            .find(|row| row.action == EditKey::SplitAtPlayhead)
            .unwrap();
        let key = split.chord.unwrap().label();
        let alternate = split.browser_alternative.unwrap().label();
        assert!(matches_search(
            split,
            &key,
            Some(&alternate),
            nw_domain::projects::add_edit::COMMAND
        ));
        assert!(matches_search(
            split,
            &key,
            Some(&alternate),
            &alternate.to_lowercase()
        ));
        assert!(!matches_search(
            split,
            &key,
            Some(&alternate),
            "no such action"
        ));
        settings
            .edit_binding(EditKey::SplitAtPlayhead, EditBinding::Override(None))
            .unwrap();
        assert_eq!(
            settings
                .draft_keymap()
                .unwrap()
                .binding(EditKey::SplitAtPlayhead),
            (None, None)
        );
        settings
            .edit_binding(EditKey::SplitAtPlayhead, EditBinding::Restore)
            .unwrap();
        assert!(!settings.has_draft_changes());
        assert_eq!(
            settings
                .draft_keymap()
                .unwrap()
                .binding(EditKey::SplitAtPlayhead),
            (split.chord, split.browser_alternative)
        );
        let proposed = Chord {
            command: false,
            alt: false,
            shift: false,
            key: Key::Up,
        };
        let conflict = settings
            .edit_binding(EditKey::NextEdit, EditBinding::Override(Some(proposed)))
            .unwrap_err();
        assert_eq!(conflict.code, "SHORTCUT_CONFLICT");
        assert!(!settings.has_draft_changes());
        let proposed = Chord {
            key: Key::M,
            ..proposed
        };
        settings
            .edit_binding(EditKey::NextEdit, EditBinding::Override(Some(proposed)))
            .unwrap();
        assert!(settings.has_draft_changes());
        assert_eq!(
            settings
                .view
                .as_ref()
                .unwrap()
                .keymap
                .binding(EditKey::NextEdit)
                .0
                .unwrap()
                .key,
            Key::Down
        );
        let keymap = settings.draft_keymap().unwrap();
        self.save_shortcuts(ctx);
        json!(shortcuts::View::new(Revision(8), keymap))
    }
}
