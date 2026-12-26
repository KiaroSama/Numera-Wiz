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

/// Detect whether `target` was pressed on this frame regardless of active OS layout (EN/FA).
pub(super) fn layout_independent_key_pressed(
    ctx: &egui::Context,
    target: Key,
    required_mods: Modifiers,
) -> bool {
    if ctx.egui_wants_keyboard_input() && !required_mods.command && !required_mods.ctrl {
        return false;
    }
    ctx.input(|input| {
        for ev in &input.events {
            match ev {
                Event::Key {
                    key,
                    physical_key,
                    pressed: true,
                    repeat: false,
                    modifiers,
                } => {
                    let mods_match = modifiers.command == required_mods.command
                        && modifiers.ctrl == required_mods.ctrl
                        && modifiers.shift == required_mods.shift
                        && modifiers.alt == required_mods.alt;
                    if mods_match && (*physical_key == Some(target) || *key == target) {
                        return true;
                    }
                }
                Event::Text(text)
                    if !required_mods.command
                        && !required_mods.ctrl
                        && !required_mods.alt
                        && !required_mods.shift =>
                {
                    if let Some(ch) = text.chars().next()
                        && text.chars().count() == 1
                        && canonical_key_from_char(ch) == Some(target)
                    {
                        return true;
                    }
                }
                _ => {}
            }
        }
        false
    })
}

#[cfg(test)]
mod tests {
    use super::*;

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
    }
}
