//! Keep physical codes (games and shortcuts) separate from the text generated
//! by the current keyboard layout. Both enums follow the UI Events key names.

use servo::{
    Code, ImeEvent, InputEvent, Key, KeyState, KeyboardEvent, Location, Modifiers, NamedKey,
};
use winit::event::{ElementState, KeyEvent};
use winit::keyboard::{
    Key as WinitKey, KeyCode, KeyLocation, NamedKey as WinitNamedKey, NativeKey, PhysicalKey,
};

use super::{Composition, Input, Layer};
use crate::hooks::{Src, map_key};

impl Input {
    pub(super) fn key(&mut self, layer: &Layer, event: &KeyEvent) -> Option<&'static str> {
        // A Unicode packet's scan code carries text, not a physical key.
        // Handle it before shortcut matching and never create a key gesture.
        match unicode_packet(
            &event.logical_key,
            event.text.as_deref(),
            event.state,
            event.repeat,
            self.modifiers,
            self.ime_session || self.composition != Composition::Idle,
        ) {
            Packet::Text(text) => {
                layer.send(InputEvent::Ime(ImeEvent::Commit(text.to_owned())));
                return None;
            }
            Packet::Ignore => return None,
            Packet::Other => {}
        }
        if self.composition == Composition::Cleared {
            self.end_composition(layer);
        }
        let pressed = event.state == ElementState::Pressed;
        let physical = event.physical_key;
        if !pressed && let Some(i) = self.shortcuts.iter().position(|&code| code == physical) {
            self.shortcuts.swap_remove(i);
            return None;
        }

        let code = dom_code(physical);
        let key = dom_key(&event.logical_key);
        if pressed && let Some(action) = shortcut(&key, code, self.modifiers, layer.src) {
            if !self.shortcuts.contains(&physical) {
                self.shortcuts.push(physical);
            }
            if !event.repeat || matches!(action, "zoom_in" | "zoom_out" | "next_tab" | "prev_tab") {
                return Some(action);
            }
            return None;
        }
        let location = match event.location {
            KeyLocation::Standard => Location::Standard,
            KeyLocation::Left => Location::Left,
            KeyLocation::Right => Location::Right,
            KeyLocation::Numpad => Location::Numpad,
        };
        layer.send(InputEvent::Keyboard(KeyboardEvent::new_without_event(
            if pressed {
                KeyState::Down
            } else {
                KeyState::Up
            },
            key,
            code,
            location,
            self.modifiers,
            event.repeat,
            self.composition == Composition::Active,
        )));
        None
    }
}

#[derive(Debug, PartialEq)]
enum Packet<'a> {
    Other,
    Ignore,
    Text(&'a str),
}

// Winit 0.30 exposes VK_PACKET as Unidentified even when WM_CHAR supplied
// valid UTF-16. Only accept one complete Unicode scalar from that exact key.
// Invalid and unpaired surrogates are already None at winit's UTF-8 boundary.
fn unicode_packet<'a>(
    key: &WinitKey,
    text: Option<&'a str>,
    state: ElementState,
    repeat: bool,
    modifiers: Modifiers,
    composing: bool,
) -> Packet<'a> {
    const VK_PACKET: u16 = 0xE7;
    if !matches!(key, WinitKey::Unidentified(NativeKey::Windows(VK_PACKET))) {
        return Packet::Other;
    }
    if state != ElementState::Pressed
        || repeat
        || composing
        || !(modifiers - Modifiers::SHIFT).is_empty()
    {
        return Packet::Ignore;
    }
    let Some(text) = text else {
        return Packet::Ignore;
    };
    let mut chars = text.chars();
    match (chars.next(), chars.next()) {
        (Some(ch), None)
            if !ch.is_control()
                && !matches!(ch, '\u{2028}' | '\u{2029}' | '\u{fffd}'..='\u{ffff}') =>
        {
            Packet::Text(text)
        }
        _ => Packet::Ignore,
    }
}

fn shortcut(key: &Key, code: Code, modifiers: Modifiers, src: Src) -> Option<&'static str> {
    if modifiers.intersects(Modifiers::META | Modifiers::ALT_GRAPH) {
        return None;
    }
    let ctrl = modifiers.ctrl();
    let shift = modifiers.shift();
    let alt = modifiers.alt();
    if ctrl && alt {
        // AltGr can be reported as right Alt + Ctrl on Windows.
        return None;
    }
    let vk = match code {
        Code::BrowserBack => return Some("back"),
        Code::BrowserForward => return Some("forward"),
        Code::BrowserRefresh => return Some("reload"),
        Code::BrowserStop => return Some("stop"),
        Code::BrowserHome => return Some("home"),
        Code::BrowserSearch => return Some("focus_address"),
        Code::F3 => 0x72,
        Code::F4 => 0x73,
        Code::F5 => 0x74,
        Code::F6 => 0x75,
        Code::F11 => 0x7a,
        Code::F12 => 0x7b,
        Code::Numpad0 => 0x60,
        Code::NumpadAdd => 0x6b,
        Code::NumpadSubtract => 0x6d,
        _ => {
            let logical = key.legacy_keycode();
            if logical != 0 {
                logical
            } else if ctrl || alt {
                // Retain browser keys in non-Latin layouts (e.g. Hangul).
                match code {
                    Code::KeyA => b'A',
                    Code::KeyB => b'B',
                    Code::KeyD => b'D',
                    Code::KeyE => b'E',
                    Code::KeyF => b'F',
                    Code::KeyG => b'G',
                    Code::KeyH => b'H',
                    Code::KeyI => b'I',
                    Code::KeyJ => b'J',
                    Code::KeyK => b'K',
                    Code::KeyL => b'L',
                    Code::KeyN => b'N',
                    Code::KeyO => b'O',
                    Code::KeyP => b'P',
                    Code::KeyR => b'R',
                    Code::KeyS => b'S',
                    Code::KeyT => b'T',
                    Code::KeyU => b'U',
                    Code::KeyW => b'W',
                    Code::Digit0 => b'0',
                    Code::Digit1 => b'1',
                    Code::Digit2 => b'2',
                    Code::Digit3 => b'3',
                    Code::Digit4 => b'4',
                    Code::Digit5 => b'5',
                    Code::Digit6 => b'6',
                    Code::Digit7 => b'7',
                    Code::Digit8 => b'8',
                    Code::Digit9 => b'9',
                    _ => return None,
                }
                .into()
            } else {
                return None;
            }
        }
    };

    map_key(vk, ctrl, shift, alt, src).or_else(|| {
        // These were built into the platform webviews. Servo has no browser
        // shell to handle them when the page has focus.
        if !matches!(src, Src::Tab(_)) {
            return None;
        }
        match (vk, ctrl, shift, alt) {
            (0x74, false, false, false) | (0x52, true, false, false) => Some("reload"),
            (0x25, false, false, true) => Some("back"),
            (0x27, false, false, true) => Some("forward"),
            (0x50, true, false, false) => Some("print"),
            (0xbb | 0x6b, true, _, false) => Some("zoom_in"),
            (0xbd | 0x6d, true, _, false) => Some("zoom_out"),
            (0x30 | 0x60, true, false, false) => Some("zoom_reset"),
            _ => None,
        }
    })
}

// Compile-time mapping avoids relying on Debug output or allocating strings
// on every key event. The Super keys have different names on the web.
macro_rules! translate {
    ($value:expr, $from:ident => $to:ident, $($name:ident),* $(,)?) => {
        match $value {
            $($from::$name => $to::$name,)*
            _ => $to::Unidentified,
        }
    }
}

fn dom_code(physical: PhysicalKey) -> Code {
    let PhysicalKey::Code(code) = physical else {
        return Code::Unidentified;
    };
    match code {
        KeyCode::SuperLeft => Code::MetaLeft,
        KeyCode::SuperRight => Code::MetaRight,
        _ => translate!(code, KeyCode => Code,
            Backquote, Backslash, BracketLeft, BracketRight, Comma, Digit0, Digit1, Digit2,
            Digit3, Digit4, Digit5, Digit6, Digit7, Digit8, Digit9, Equal, IntlBackslash,
            IntlRo, IntlYen, KeyA, KeyB, KeyC, KeyD, KeyE, KeyF, KeyG, KeyH, KeyI, KeyJ,
            KeyK, KeyL, KeyM, KeyN, KeyO, KeyP, KeyQ, KeyR, KeyS, KeyT, KeyU, KeyV, KeyW,
            KeyX, KeyY, KeyZ, Minus, Period, Quote, Semicolon, Slash, AltLeft, AltRight,
            Backspace, CapsLock, ContextMenu, ControlLeft, ControlRight, Enter, ShiftLeft,
            ShiftRight, Space, Tab, Convert, KanaMode, Lang1, Lang2, Lang3, Lang4, Lang5,
            NonConvert, Delete, End, Help, Home, Insert, PageDown, PageUp, ArrowDown, ArrowLeft,
            ArrowRight, ArrowUp, NumLock, Numpad0, Numpad1, Numpad2, Numpad3, Numpad4, Numpad5,
            Numpad6, Numpad7, Numpad8, Numpad9, NumpadAdd, NumpadBackspace, NumpadClear,
            NumpadClearEntry, NumpadComma, NumpadDecimal, NumpadDivide, NumpadEnter, NumpadEqual,
            NumpadHash, NumpadMemoryAdd, NumpadMemoryClear, NumpadMemoryRecall, NumpadMemoryStore,
            NumpadMemorySubtract, NumpadMultiply, NumpadParenLeft, NumpadParenRight, NumpadStar,
            NumpadSubtract, Escape, Fn, FnLock, PrintScreen, ScrollLock, Pause, BrowserBack,
            BrowserFavorites, BrowserForward, BrowserHome, BrowserRefresh, BrowserSearch, BrowserStop,
            Eject, LaunchApp1, LaunchApp2, LaunchMail, MediaPlayPause, MediaSelect, MediaStop,
            MediaTrackNext, MediaTrackPrevious, Power, Sleep, AudioVolumeDown, AudioVolumeMute,
            AudioVolumeUp, WakeUp, Abort, Resume, Suspend, Again, Copy, Cut, Find, Open, Paste,
            Props, Select, Undo, Hiragana, Katakana, F1, F2, F3, F4, F5, F6, F7, F8, F9,
            F10, F11, F12, F13, F14, F15, F16, F17, F18, F19, F20, F21, F22, F23, F24,
            F25, F26, F27, F28, F29, F30, F31, F32, F33, F34, F35,
        ),
    }
}

fn dom_key(key: &WinitKey) -> Key {
    match key {
        WinitKey::Character(text) => Key::Character(text.to_string()),
        WinitKey::Dead(_) => Key::Named(NamedKey::Dead),
        WinitKey::Unidentified(_) => Key::Named(NamedKey::Unidentified),
        WinitKey::Named(WinitNamedKey::Space) => Key::Character(" ".into()),
        WinitKey::Named(WinitNamedKey::Super) => Key::Named(NamedKey::Meta),
        WinitKey::Named(name) => Key::Named(translate!(*name, WinitNamedKey => NamedKey,
            Alt, AltGraph, CapsLock, Control, Fn, FnLock, NumLock, ScrollLock, Shift, Symbol,
            SymbolLock, Meta, Enter, Tab, ArrowDown, ArrowLeft, ArrowRight, ArrowUp, End, Home,
            PageDown, PageUp, Backspace, Clear, Copy, CrSel, Cut, Delete, EraseEof, ExSel, Insert,
            Paste, Redo, Undo, Accept, Again, Attn, Cancel, ContextMenu, Escape, Execute, Find,
            Help, Pause, Play, Props, Select, ZoomIn, ZoomOut, BrightnessDown, BrightnessUp,
            Eject, LogOff, Power, PowerOff, PrintScreen, Hibernate, Standby, WakeUp, AllCandidates,
            Alphanumeric, CodeInput, Compose, Convert, FinalMode, GroupFirst, GroupLast, GroupNext,
            GroupPrevious, ModeChange, NextCandidate, NonConvert, PreviousCandidate, Process,
            SingleCandidate, HangulMode, HanjaMode, JunjaMode, Eisu, Hankaku, Hiragana,
            HiraganaKatakana, KanaMode, KanjiMode, Katakana, Romaji, Zenkaku, ZenkakuHankaku,
            Soft1, Soft2, Soft3, Soft4, ChannelDown, ChannelUp, Close, MailForward, MailReply,
            MailSend, MediaClose, MediaFastForward, MediaPause, MediaPlay, MediaPlayPause, MediaRecord,
            MediaRewind, MediaStop, MediaTrackNext, MediaTrackPrevious, New, Open, Print, Save,
            SpellCheck, AudioVolumeDown, AudioVolumeUp, AudioVolumeMute, MicrophoneToggle,
            MicrophoneVolumeDown, MicrophoneVolumeUp, MicrophoneVolumeMute, SpeechCorrectionList,
            SpeechInputToggle, LaunchApplication1, LaunchApplication2, LaunchCalendar, LaunchContacts,
            LaunchMail, LaunchMediaPlayer, LaunchMusicPlayer, LaunchPhone, LaunchScreenSaver,
            LaunchSpreadsheet, LaunchWebBrowser, LaunchWebCam, LaunchWordProcessor, BrowserBack,
            BrowserFavorites, BrowserForward, BrowserHome, BrowserRefresh, BrowserSearch, BrowserStop,
            F1, F2, F3, F4, F5, F6, F7, F8, F9, F10, F11, F12, F13, F14, F15, F16, F17,
            F18, F19, F20, F21, F22, F23, F24, F25, F26, F27, F28, F29, F30, F31, F32,
            F33, F34, F35,
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_unicode_packets_accept_one_complete_character() {
        let key = WinitKey::Unidentified(NativeKey::Windows(0xe7));
        for text in ["한", "글", "A", " ", "中", "🙂"] {
            let units: Vec<_> = text.encode_utf16().collect();
            let decoded = String::from_utf16(&units).ok();
            assert_eq!(
                unicode_packet(
                    &key,
                    decoded.as_deref(),
                    ElementState::Pressed,
                    false,
                    Modifiers::empty(),
                    false
                ),
                Packet::Text(text)
            );
        }
        for units in [vec![0xd800], vec![0xdfff], vec![0xdfff, 0xd800]] {
            let invalid = String::from_utf16(&units).ok();
            assert_eq!(
                unicode_packet(
                    &key,
                    invalid.as_deref(),
                    ElementState::Pressed,
                    false,
                    Modifiers::empty(),
                    false
                ),
                Packet::Ignore
            );
        }
        for text in ["", "ab", "\0", "\r", "\t", "\x1b", "\u{2028}", "\u{fffd}"] {
            assert_eq!(
                unicode_packet(
                    &key,
                    Some(text),
                    ElementState::Pressed,
                    false,
                    Modifiers::empty(),
                    false
                ),
                Packet::Ignore
            );
        }
    }

    #[test]
    fn packets_do_not_trigger_shortcuts_repeats_or_extra_ime_commits() {
        let key = WinitKey::Unidentified(NativeKey::Windows(0xe7));
        let once = |key: &WinitKey, state, repeat, mods, ime| {
            unicode_packet(key, Some("L"), state, repeat, mods, ime)
        };
        use ElementState::{Pressed, Released};
        let none = Modifiers::empty();
        assert_eq!(
            once(&key, Pressed, false, Modifiers::SHIFT, false),
            Packet::Text("L")
        );
        assert_eq!(once(&key, Released, false, none, false), Packet::Ignore);
        assert_eq!(once(&key, Pressed, true, none, false), Packet::Ignore);
        assert_eq!(once(&key, Pressed, false, none, true), Packet::Ignore);
        for mods in [
            Modifiers::CONTROL,
            Modifiers::ALT,
            Modifiers::ALT_GRAPH,
            Modifiers::META,
        ] {
            assert_eq!(once(&key, Pressed, false, mods, false), Packet::Ignore);
        }
        for key in [
            WinitKey::Unidentified(NativeKey::Windows(0xe5)), // VK_PROCESSKEY
            WinitKey::Unidentified(NativeKey::Xkb(0xe7)),
            WinitKey::Named(WinitNamedKey::Process),
            WinitKey::Character("L".into()),
        ] {
            assert_eq!(once(&key, Pressed, false, none, false), Packet::Other);
        }
    }

    #[test]
    fn physical_and_logical_keys_remain_distinct() {
        assert_eq!(
            dom_code(PhysicalKey::Code(KeyCode::SuperRight)),
            Code::MetaRight
        );
        assert_eq!(dom_code(PhysicalKey::Code(KeyCode::KeyH)), Code::KeyH);
        assert_eq!(
            dom_key(&WinitKey::Character("ㅗ".into())),
            Key::Character("ㅗ".into())
        );
        assert_eq!(
            dom_key(&WinitKey::Named(WinitNamedKey::Space)),
            Key::Character(" ".into())
        );
        assert_eq!(
            dom_key(&WinitKey::Named(WinitNamedKey::HangulMode)),
            Key::Named(NamedKey::HangulMode)
        );
    }

    #[test]
    fn browser_commands_work_in_content_without_stealing_editing_shortcuts() {
        let tab = Src::Tab(23);
        let ctrl = Modifiers::CONTROL;
        let key = |value: &str| Key::Character(value.into());
        assert_eq!(
            shortcut(&key("l"), Code::KeyL, ctrl, tab),
            Some("focus_address")
        );
        assert_eq!(
            shortcut(&key("ㅣ"), Code::KeyL, ctrl, tab),
            Some("focus_address")
        );
        assert_eq!(
            shortcut(&key("+"), Code::Equal, ctrl | Modifiers::SHIFT, tab),
            Some("zoom_in")
        );
        assert_eq!(shortcut(&key("r"), Code::KeyR, ctrl, tab), Some("reload"));
        assert_eq!(shortcut(&key("v"), Code::KeyV, ctrl, tab), None);
        assert_eq!(
            shortcut(&key("ł"), Code::KeyL, ctrl | Modifiers::ALT, tab),
            None
        );
        assert_eq!(
            shortcut(
                &Key::Named(NamedKey::Escape),
                Code::Escape,
                Modifiers::empty(),
                Src::Popup
            ),
            Some("close_popup")
        );
    }
}
