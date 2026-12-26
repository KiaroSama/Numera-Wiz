//! Keyboard-layout-independent shortcut resolver supporting English and Persian (`FA` ISIRI 9147).
use eframe::egui::{self, Event, Key, Modifiers};

/// Map a physical QWERTY letter or Persian keyboard character to a canonical `egui::Key`.
pub(super) fn canonical_key_from_char(ch: char) -> Option<Key> {
    match ch.to_ascii_lowercase() {
        // Latin direct
        'a' => Some(Key::A),
        'b' => Some(Key::B),
        'c' => Some(Key::C),
        'd' => Some(Key::D),
        'e' => Some(Key::E),
        'f' => Some(Key::F),
        'g' => Some(Key::G),
        'h' => Some(Key::H),
        'i' => Some(Key::I),
        'j' => Some(Key::J),
        'k' => Some(Key::K),
        'l' => Some(Key::L),
        'm' => Some(Key::M),
        'n' => Some(Key::N),
        'o' => Some(Key::O),
        'p' => Some(Key::P),
        'q' => Some(Key::Q),
        'r' => Some(Key::R),
        's' => Some(Key::S),
        't' => Some(Key::T),
        'u' => Some(Key::U),
        'v' => Some(Key::V),
        'w' => Some(Key::W),
        'x' => Some(Key::X),
        'y' => Some(Key::Y),
        'z' => Some(Key::Z),
        ',' => Some(Key::Comma),
        ';' => Some(Key::Semicolon),
        // Persian standard & ISIRI 9147 physical-key equivalents
        'ض' => Some(Key::Q),
        'ص' => Some(Key::W),
        'ث' => Some(Key::E),
        'ق' => Some(Key::R),
        'ف' => Some(Key::T),
        'غ' => Some(Key::Y),
        'ع' => Some(Key::U),
        'ه' => Some(Key::I),
        'خ' => Some(Key::O),
        'ح' => Some(Key::P),
        'ش' => Some(Key::A),
        'س' => Some(Key::S),
        'ی' | 'ي' => Some(Key::D),
        'ب' => Some(Key::F),
        'ل' => Some(Key::G),
        'ا' | 'آ' => Some(Key::H),
        'ت' => Some(Key::J),
        'ن' => Some(Key::K),
        'م' => Some(Key::L),
        'ک' | 'ك' => Some(Key::Semicolon),
        'ظ' => Some(Key::Z),
        'ط' => Some(Key::X),
        'ز' | 'ژ' => Some(Key::C),
        'ر' => Some(Key::V),
        'ذ' => Some(Key::B),
        'د' => Some(Key::N),
        'پ' | 'ئ' => Some(Key::M),
        'و' => Some(Key::Comma),
        _ => None,
    }
}

/// Detect whether `target` was pressed on this frame regardless of active OS layout (EN/FA),
/// consuming the matching event so downstream handlers do not double-trigger it.
pub(super) fn layout_independent_key_pressed(
    ctx: &egui::Context,
    target: Key,
    required_mods: Modifiers,
) -> bool {
    if ctx.egui_wants_keyboard_input() && !required_mods.command && !required_mods.ctrl {
        return false;
    }
    ctx.input_mut(|input| {
        let matched = input.events.iter().position(|ev| match ev {
            Event::Key {
                key,
                physical_key,
                pressed: true,
                repeat: false,
                modifiers,
            } => {
                modifiers.matches_logically(required_mods)
                    && (*physical_key == Some(target) || *key == target)
            }
            Event::Text(text)
                if !required_mods.command
                    && !required_mods.ctrl
                    && !required_mods.alt
                    && !required_mods.shift =>
            {
                text.chars().count() == 1
                    && text.chars().next().and_then(canonical_key_from_char) == Some(target)
            }
            _ => false,
        });
        if let Some(idx) = matched {
            input.events.remove(idx);
            true
        } else {
            false
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run_check(events: Vec<Event>, target: Key, mods: Modifiers) -> (bool, bool) {
        let ctx = egui::Context::default();
        let mut first = false;
        let mut second = false;
        let input = egui::RawInput {
            events,
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| {
            first = layout_independent_key_pressed(ui.ctx(), target, mods);
            second = layout_independent_key_pressed(ui.ctx(), target, mods);
        });
        out.textures_delta.clear();
        (first, second)
    }

    #[test]
    fn persian_keyboard_characters_map_to_matching_physical_keys() {
        assert_eq!(canonical_key_from_char('ر'), Some(Key::V));
        assert_eq!(canonical_key_from_char('ز'), Some(Key::C));
        assert_eq!(canonical_key_from_char('ظ'), Some(Key::Z));
        assert_eq!(canonical_key_from_char('ه'), Some(Key::I));
        assert_eq!(canonical_key_from_char('خ'), Some(Key::O));
        assert_eq!(canonical_key_from_char('ن'), Some(Key::K));
        assert_eq!(canonical_key_from_char('م'), Some(Key::L));
        assert_eq!(canonical_key_from_char('ت'), Some(Key::J));
        assert_eq!(canonical_key_from_char('س'), Some(Key::S));
        assert_eq!(canonical_key_from_char('پ'), Some(Key::M));
        assert_eq!(canonical_key_from_char('ئ'), Some(Key::M));
        assert_eq!(canonical_key_from_char('و'), Some(Key::Comma));
        assert_eq!(canonical_key_from_char('ک'), Some(Key::Semicolon));
        for ch in 'a'..='z' {
            assert!(canonical_key_from_char(ch).is_some(), "missing latin {ch}");
        }
        for fa in [
            'ض', 'ص', 'ث', 'ق', 'ف', 'غ', 'ع', 'ح', 'ش', 'ی', 'ي', 'ب', 'ل', 'ا', 'آ', 'ك', 'ط',
            'ژ', 'ذ', 'د',
        ] {
            assert!(
                canonical_key_from_char(fa).is_some(),
                "missing persian {fa}"
            );
        }
        assert_eq!(canonical_key_from_char(','), Some(Key::Comma));
        assert_eq!(canonical_key_from_char(';'), Some(Key::Semicolon));
        assert_eq!(canonical_key_from_char('!'), None);
    }

    #[test]
    fn layout_independent_key_pressed_consumes_once_and_matches_ctrl_command() {
        let cmd_k = Event::Key {
            key: Key::K,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::COMMAND,
        };
        assert_eq!(
            run_check(vec![cmd_k], Key::K, Modifiers::COMMAND),
            (true, false)
        );

        let win_ctrl_k = Event::Key {
            key: Key::K,
            physical_key: Some(Key::K),
            pressed: true,
            repeat: false,
            modifiers: Modifiers {
                ctrl: true,
                command: true,
                ..Default::default()
            },
        };
        assert_eq!(
            run_check(vec![win_ctrl_k], Key::K, Modifiers::COMMAND),
            (true, false)
        );

        let plain_v = Event::Key {
            key: Key::V,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        assert_eq!(
            run_check(vec![plain_v], Key::V, Modifiers::NONE),
            (true, false)
        );

        assert_eq!(
            run_check(vec![Event::Text("ر".into())], Key::V, Modifiers::NONE),
            (true, false)
        );
        assert_eq!(
            run_check(vec![Event::Text("ر".into())], Key::V, Modifiers::COMMAND),
            (false, false)
        );
    }
}
