//! Route shared keyboard bindings after text, IME and modal focus are resolved.
use super::*;
use nw_domain::{
    projects::grid_tick,
    shortcuts::{self, Action as EditKey, Chord, Key, Keymap, Scope},
};
mod retained;
use retained::RetainedKeymap;

#[derive(Default)]
pub(crate) struct ProjectShortcuts {
    view: Option<shortcuts::View>,
    pub(super) open: bool,
    draft: String,
    composing: bool,
    retained: RetainedKeymap,
}

impl ProjectShortcuts {
    pub(crate) fn accept(
        &mut self,
        result: Value,
        receipt: Option<&str>,
        update: bool,
    ) -> Result<(), String> {
        if update && receipt.is_none() {
            return Err("Shortcut settings acknowledgement has no receipt".into());
        }
        let view: shortcuts::View =
            serde_json::from_value(result).map_err(|error| error.to_string())?;
        view.keymap.validate().map_err(|error| error.message)?;
        if self
            .view
            .as_ref()
            .is_some_and(|active| active.revision > view.revision)
        {
            return Err("The returned shortcut settings are older than the active keymap".into());
        }
        self.draft =
            serde_json::to_string_pretty(&view.keymap).map_err(|error| error.to_string())?;
        self.view = Some(view);
        self.retained = RetainedKeymap::Loaded;
        Ok(())
    }

    pub(super) fn editor_input_available(&mut self, ctx: &egui::Context) -> bool {
        let (focused, had_input) = ctx.input(|input| {
            let mut had_input = false;
            for event in &input.raw.events {
                if let egui::Event::Ime(ime) = event {
                    had_input = true;
                    #[allow(deprecated)]
                    match ime {
                        egui::ImeEvent::Preedit { text, .. } => self.composing = !text.is_empty(),
                        egui::ImeEvent::Commit(_) | egui::ImeEvent::Disabled => {
                            self.composing = false
                        }
                        _ => {}
                    }
                }
            }
            (input.focused, had_input)
        });
        if !focused {
            self.composing = false;
        }
        focused && !had_input && !self.composing && !egui::Popup::is_any_open(ctx)
    }

    pub(super) fn allows_keys(&mut self, ctx: &egui::Context) -> bool {
        self.editor_input_available(ctx)
            && !self.open
            && !ctx.text_edit_focused()
            && !matches!(self.retained, RetainedKeymap::Reading(_))
    }

    pub(super) fn pressed(&self, ctx: &egui::Context, action: EditKey) -> bool {
        let (primary, alternative) = self.view.as_ref().map_or_else(
            || Keymap::default().binding(action),
            |state| state.keymap.binding(action),
        );
        primary.is_some_and(|chord| consume(ctx, chord))
            || cfg!(target_arch = "wasm32") && alternative.is_some_and(|chord| consume(ctx, chord))
    }
}

fn consume(ctx: &egui::Context, chord: Chord) -> bool {
    let mut modifiers = if chord.command {
        egui::Modifiers::COMMAND
    } else {
        egui::Modifiers::NONE
    };
    modifiers.alt = chord.alt;
    modifiers.shift = chord.shift;
    let key = physical_key(chord.key);
    ctx.input_mut(|input| {
        let event = input.events.iter().position(|event| matches!(event,
            egui::Event::Key { key: active_key, pressed: true, repeat: false, modifiers: active, .. }
            if *active_key == key && active.alt == modifiers.alt && active.shift == modifiers.shift
                && active.matches_logically(modifiers)
        ));
        if let Some(event) = event {
            input.events.remove(event);
        }
        event.is_some()
    })
}

fn physical_key(key: Key) -> egui::Key {
    match key {
        Key::Left => egui::Key::ArrowLeft,
        Key::Right => egui::Key::ArrowRight,
        Key::Up => egui::Key::ArrowUp,
        Key::Down => egui::Key::ArrowDown,
        Key::Home => egui::Key::Home,
        Key::End => egui::Key::End,
        Key::Delete => egui::Key::Delete,
        Key::Backspace => egui::Key::Backspace,
        Key::Comma => egui::Key::Comma,
        Key::Period => egui::Key::Period,
        Key::Semicolon => egui::Key::Semicolon,
        Key::A => egui::Key::A,
        Key::B => egui::Key::B,
        Key::C => egui::Key::C,
        Key::D => egui::Key::D,
        Key::E => egui::Key::E,
        Key::F => egui::Key::F,
        Key::G => egui::Key::G,
        Key::H => egui::Key::H,
        Key::I => egui::Key::I,
        Key::J => egui::Key::J,
        Key::K => egui::Key::K,
        Key::L => egui::Key::L,
        Key::M => egui::Key::M,
        Key::N => egui::Key::N,
        Key::O => egui::Key::O,
        Key::P => egui::Key::P,
        Key::Q => egui::Key::Q,
        Key::R => egui::Key::R,
        Key::S => egui::Key::S,
        Key::T => egui::Key::T,
        Key::U => egui::Key::U,
        Key::V => egui::Key::V,
        Key::W => egui::Key::W,
        Key::X => egui::Key::X,
        Key::Y => egui::Key::Y,
        Key::Z => egui::Key::Z,
    }
}

impl WizApp {
    pub(super) fn project_shortcut_settings(&mut self, ctx: &egui::Context) {
        if !self.projects.shortcuts.open {
            return;
        }
        let mut open = true;
        egui::Window::new("Keyboard shortcuts")
            .id(egui::Id::unique("project-shortcut-settings"))
            .collapsible(false).resizable(true).open(&mut open)
            .show(ctx, |ui| {
                let idle = self.request_idle();
                ui.horizontal(|ui| {
                    if ui.add_enabled(idle, egui::Button::new("Reload saved shortcuts")).clicked() {
                        self.query(shortcuts::INSPECT, json!({}), Action::ShortcutMap, ui.ctx());
                    }
                    if ui.add_enabled(idle && self.projects.shortcuts.view.is_some(), egui::Button::new("Save shortcut overrides")).clicked() {
                        self.save_shortcuts(ui.ctx());
                    }
                });
                let settings = &mut self.projects.shortcuts;
                match &settings.retained {
                    RetainedKeymap::Reading(_) => { ui.small("Loading saved shortcuts…"); }
                    RetainedKeymap::Unavailable(message) => { ui.small(message); }
                    _ => {}
                }
                let preview = shortcuts::View::new(
                    Revision(0),
                    Keymap::default(),
                );
                ui.collapsing("Effective bindings", |ui| {
                    let view = settings.view.as_ref().unwrap_or(&preview);
                    egui::ScrollArea::vertical().max_height(240.0).show(ui, |ui| {
                        for scope in [Scope::Project, Scope::Timeline, Scope::Source] {
                            ui.heading(format!("{scope:?}"));
                            for row in view.effective.iter().filter(|row| row.scope == scope) {
                                let label = row.chord.map_or_else(|| "Unassigned".into(), Chord::label);
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(&row.label);
                                    ui.monospace(label);
                                    if let Some(alternative) = row.browser_alternative {
                                        ui.small(format!("Browser alternative {}", alternative.label()));
                                    }
                                });
                            }
                        }
                    });
                });
                if settings.view.is_some() {
                    ui.add_enabled(idle, egui::TextEdit::multiline(&mut settings.draft).code_editor().desired_rows(8).char_limit(16 * 1024));
                    ui.small("Use null to unassign an action. Remove an override to restore its default.");
                    ui.horizontal(|ui| {
                        if ui.button("Copy keymap JSON").clicked() {
                            ui.ctx().copy_text(settings.draft.clone());
                        }
                        if ui.add_enabled(idle, egui::Button::new("Restore defaults in draft")).clicked() {
                            settings.draft = "{\n  \"overrides\": []\n}".into();
                        }
                    });
                }
            });
        self.projects.shortcuts.open = open;
    }

    fn save_shortcuts(&mut self, ctx: &egui::Context) {
        let settings = &self.projects.shortcuts;
        let Some(view) = &settings.view else {
            return;
        };
        let input = nw_domain::commands::decode_json(settings.draft.as_bytes())
            .and_then(nw_domain::commands::parse::<Keymap>)
            .and_then(|keymap| {
                keymap.validate()?;
                let input = shortcuts::Update {
                    expected_revision: view.revision,
                    keymap,
                };
                serde_json::to_value(input)
                    .map_err(|error| nw_domain::projects::invalid(error.to_string()))
            });
        match input {
            Ok(params) => self.mutate(shortcuts::UPDATE, params, Action::ShortcutMap, ctx),
            Err(error) => self.error = Some(error.message),
        }
    }

    pub(super) fn nudge_project_clips(
        &mut self,
        edit: EditKey,
        group: &Group,
        ctx: &egui::Context,
    ) {
        let action = [
            (EditKey::MoveLeft, -1, false),
            (EditKey::MoveRight, 1, false),
            (EditKey::MoveLeftFive, -5, false),
            (EditKey::MoveRightFive, 5, false),
            (EditKey::SlipLeft, 1, true),
            (EditKey::SlipRight, -1, true),
            (EditKey::SlipLeftFive, 5, true),
            (EditKey::SlipRightFive, -5, true),
        ]
        .into_iter()
        .find(|(key, _, _)| *key == edit);
        if let Some((_, frames, slip)) = action {
            if let Some(sequence) = group.sequence.as_ref() {
                let rate = sequence.settings.frame_rate;
                match Rational::new(rate.denominator(), rate.numerator())
                    .and_then(|tick| tick.checked_mul(Rational::new(frames, 1)?))
                {
                    Ok(delta) => self.project_edit_clips(
                        if slip {
                            ClipEdit::Slip(delta)
                        } else {
                            ClipEdit::Move(delta)
                        },
                        ctx,
                    ),
                    Err(error) => self.error = Some(error.message),
                }
            }
            return;
        }
        if matches!(edit, EditKey::TrackUp | EditKey::TrackDown) {
            self.nudge_project_track(edit == EditKey::TrackDown, group, ctx);
        }
    }

    fn nudge_project_track(&mut self, forward: bool, group: &Group, ctx: &egui::Context) {
        let ids = self.project_clip_targets(false).unwrap_or_default();
        let [id] = ids.as_slice() else {
            self.status = "Select one clip to move to another track.".into();
            return;
        };
        let track_id = group
            .viewport
            .items
            .iter()
            .find(|clip| clip.id.as_str() == id.as_str())
            .map(|clip| &clip.track_id)
            .or_else(|| {
                group
                    .clip
                    .as_ref()
                    .filter(|_| group.view.clip.as_deref() == Some(id.as_str()))
                    .map(|clip| &clip.track_id)
            });
        let Some(origin) = track_id.and_then(|track_id| {
            group
                .tracks
                .items
                .iter()
                .find(|track| track.id == *track_id)
        }) else {
            return;
        };
        let tracks = group
            .tracks
            .items
            .iter()
            .filter(|track| track.kind == origin.kind);
        let target = if forward {
            tracks
                .filter(|track| track.order > origin.order)
                .min_by_key(|track| track.order)
        } else {
            tracks
                .filter(|track| track.order < origin.order)
                .max_by_key(|track| track.order)
        };
        if let Some(target) = target {
            self.mutate_project("clips.move", json!({
                "clip_ids":[id],"target_track_id":target.id,"delta":Rational::ZERO,"collision":"reject","link_policy":"expand"
            }), ctx);
        }
    }

    pub(super) fn set_project_playhead(&mut self, at: Rational) {
        self.projects.forms.preview_at =
            forms::ExactForm::new(&at.numerator().to_string(), &at.denominator().to_string());
        self.stop_project_playback();
        self.projects.preview_frame = None;
        self.status = format!("Playhead at {} seconds.", exact(at));
    }

    pub(super) fn selected_clip_edge(
        &self,
        group: &Group,
        end: bool,
    ) -> Result<Option<Rational>, &'static str> {
        let Some(ids) = self.project_clip_ids_for_navigation(group) else {
            return Ok(None);
        };
        let mut times = Vec::new();
        for id in ids {
            if let Some(clip) = group
                .viewport
                .items
                .iter()
                .find(|clip| clip.id.as_str() == id)
            {
                times.push((clip.sequence_start, clip.duration));
            } else if let Some(clip) = group
                .clip
                .as_ref()
                .filter(|_| group.view.clip.as_deref() == Some(id.as_str()))
            {
                times.push((clip.sequence_start, clip.duration));
            } else {
                return Err("Select clips inside the captured timeline to seek their edges.");
            }
        }
        if !end {
            return Ok(times.into_iter().map(|(start, _)| start).min());
        }
        let rate = group
            .sequence
            .as_ref()
            .ok_or("Select a sequence.")?
            .settings
            .frame_rate;
        let frame = Rational::new(rate.denominator(), rate.numerator())
            .map_err(|_| "Invalid sequence frame grid.")?;
        let edges = times
            .into_iter()
            .map(|(start, duration)| {
                let last = start.checked_add(duration)?.checked_sub(frame)?.max(start);
                grid_tick(last, rate)?;
                Ok(last)
            })
            .collect::<nw_domain::Result<Vec<_>>>()
            .map_err(|_| "The selected end is outside the sequence frame grid.")?;
        Ok(edges.into_iter().max())
    }
}
