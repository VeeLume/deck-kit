// build.rs
// Generates key_enum.rs and key_mapping.rs from KEY_TABLE.
// Scan codes are PS/2 Set 1 make codes hardcoded in this table.
// No Windows API calls at compile time.

/// KEY_TABLE columns: (w3c_name, scan_code, is_extended, vk_code, doc)
///
/// w3c_name:    Key enum variant name, following W3C UIEvents KeyboardEvent.code.
///              https://www.w3.org/TR/uievents-code/
/// scan_code:   PS/2 Set 1 make code. 0 = no standard scan code (VK fallback at runtime).
/// is_extended: true if the key requires an E0 prefix byte.
/// vk_code:     Windows Virtual Key code. Used in two ways:
///              1. Reverse lookup in key_from_vk (VK → Key).
///              2. Runtime scan-code resolution for keys with scan_code = 0.
///              ⚠ OEM/punctuation key VK codes (Backquote, Minus, Semicolon, etc.) are
///              the US ANSI values and will differ on non-US keyboard layouts. This only
///              affects key_from_vk for those keys; sending always uses scan_code directly
///              and is layout-independent.
///              0 = no canonical VK (key distinguishable only by scan code).
/// doc:         Documentation string emitted as a /// comment on the variant.
const KEY_TABLE: &[(&str, u16, bool, u32, &str)] = &[
    // ── Escape ────────────────────────────────────────────────────────────────
    ("Escape", 0x01, false, 0x1B, "`Escape` or `Esc`"),
    // ── Function keys F1–F12 ──────────────────────────────────────────────────
    ("F1", 0x3B, false, 0x70, "`F1`"),
    ("F2", 0x3C, false, 0x71, "`F2`"),
    ("F3", 0x3D, false, 0x72, "`F3`"),
    ("F4", 0x3E, false, 0x73, "`F4`"),
    ("F5", 0x3F, false, 0x74, "`F5`"),
    ("F6", 0x40, false, 0x75, "`F6`"),
    ("F7", 0x41, false, 0x76, "`F7`"),
    ("F8", 0x42, false, 0x77, "`F8`"),
    ("F9", 0x43, false, 0x78, "`F9`"),
    ("F10", 0x44, false, 0x79, "`F10`"),
    ("F11", 0x57, false, 0x7A, "`F11`"),
    ("F12", 0x58, false, 0x7B, "`F12`"),
    // ── Extended function keys F13–F24 ────────────────────────────────────────
    // No universal PS/2 scan codes; resolved at runtime via MapVirtualKeyW.
    ("F13", 0, false, 0x7C, "`F13`"),
    ("F14", 0, false, 0x7D, "`F14`"),
    ("F15", 0, false, 0x7E, "`F15`"),
    ("F16", 0, false, 0x7F, "`F16`"),
    ("F17", 0, false, 0x80, "`F17`"),
    ("F18", 0, false, 0x81, "`F18`"),
    ("F19", 0, false, 0x82, "`F19`"),
    ("F20", 0, false, 0x83, "`F20`"),
    ("F21", 0, false, 0x84, "`F21`"),
    ("F22", 0, false, 0x85, "`F22`"),
    ("F23", 0, false, 0x86, "`F23`"),
    ("F24", 0, false, 0x87, "`F24`"),
    // ── Digit row ─────────────────────────────────────────────────────────────
    (
        "Backquote",
        0x29,
        false,
        0xC0,
        "`` ` ~ ``. Located to the left of `Digit1`.",
    ),
    ("Digit1", 0x02, false, 0x31, "`1 !`"),
    ("Digit2", 0x03, false, 0x32, "`2 @`"),
    ("Digit3", 0x04, false, 0x33, "`3 #`"),
    ("Digit4", 0x05, false, 0x34, "`4 $`"),
    ("Digit5", 0x06, false, 0x35, "`5 %`"),
    ("Digit6", 0x07, false, 0x36, "`6 ^`"),
    ("Digit7", 0x08, false, 0x37, "`7 &`"),
    ("Digit8", 0x09, false, 0x38, "`8 *`"),
    ("Digit9", 0x0A, false, 0x39, "`9 (`"),
    ("Digit0", 0x0B, false, 0x30, "`0 )`"),
    ("Minus", 0x0C, false, 0xBD, "`- _`"),
    ("Equal", 0x0D, false, 0xBB, "`= +`"),
    (
        "Backspace",
        0x0E,
        false,
        0x08,
        "`Backspace` or `⌫`. Labeled `Delete` on Apple keyboards.",
    ),
    // ── Tab / QWERTY row ──────────────────────────────────────────────────────
    ("Tab", 0x0F, false, 0x09, "`Tab ⇥`"),
    ("KeyQ", 0x10, false, 0x51, "`Q`"),
    ("KeyW", 0x11, false, 0x57, "`W`"),
    ("KeyE", 0x12, false, 0x45, "`E`"),
    ("KeyR", 0x13, false, 0x52, "`R`"),
    ("KeyT", 0x14, false, 0x54, "`T`"),
    ("KeyY", 0x15, false, 0x59, "`Y`"),
    ("KeyU", 0x16, false, 0x55, "`U`"),
    ("KeyI", 0x17, false, 0x49, "`I`"),
    ("KeyO", 0x18, false, 0x4F, "`O`"),
    ("KeyP", 0x19, false, 0x50, "`P`"),
    ("BracketLeft", 0x1A, false, 0xDB, "`[ {`"),
    ("BracketRight", 0x1B, false, 0xDD, "`] }`"),
    ("Backslash", 0x2B, false, 0xDC, "`\\ |`"),
    (
        "Enter",
        0x1C,
        false,
        0x0D,
        "`Enter` or `Return`. Also called `Return` on Apple keyboards.",
    ),
    // ── CapsLock / home row ───────────────────────────────────────────────────
    ("CapsLock", 0x3A, false, 0x14, "`CapsLock`"),
    ("KeyA", 0x1E, false, 0x41, "`A`"),
    ("KeyS", 0x1F, false, 0x53, "`S`"),
    ("KeyD", 0x20, false, 0x44, "`D`"),
    ("KeyF", 0x21, false, 0x46, "`F`"),
    ("KeyG", 0x22, false, 0x47, "`G`"),
    ("KeyH", 0x23, false, 0x48, "`H`"),
    ("KeyJ", 0x24, false, 0x4A, "`J`"),
    ("KeyK", 0x25, false, 0x4B, "`K`"),
    ("KeyL", 0x26, false, 0x4C, "`L`"),
    ("Semicolon", 0x27, false, 0xBA, "`; :`"),
    (
        "Quote",
        0x28,
        false,
        0xDE,
        "`' \"`. Single-quote and double-quote key.",
    ),
    // ── Shift / bottom alpha row ───────────────────────────────────────────────
    ("ShiftLeft", 0x2A, false, 0xA0, "`Shift` or `⇧`. Left side."),
    // ISO extra key — scan 0x56, between ShiftLeft and KeyZ. Not on US ANSI keyboards.
    (
        "IntlBackslash",
        0x56,
        false,
        0xE2,
        "Located between `ShiftLeft` and `KeyZ`. `\\ |` on UK/ISO keyboards. Not present on US ANSI keyboards.",
    ),
    // Japanese keyboards only.
    (
        "IntlYen",
        0x7D,
        false,
        0,
        "Located between `Backspace` and `Backslash` on Japanese keyboards. `\u{00a5} |`",
    ),
    (
        "IntlRo",
        0x73,
        false,
        0,
        "Located between `ShiftRight` and the numpad area on Japanese keyboards.",
    ),
    ("KeyZ", 0x2C, false, 0x5A, "`Z`"),
    ("KeyX", 0x2D, false, 0x58, "`X`"),
    ("KeyC", 0x2E, false, 0x43, "`C`"),
    ("KeyV", 0x2F, false, 0x56, "`V`"),
    ("KeyB", 0x30, false, 0x42, "`B`"),
    ("KeyN", 0x31, false, 0x4E, "`N`"),
    ("KeyM", 0x32, false, 0x4D, "`M`"),
    ("Comma", 0x33, false, 0xBC, "`, <`"),
    ("Period", 0x34, false, 0xBE, "`. >`"),
    ("Slash", 0x35, false, 0xBF, "`/ ?`"),
    (
        "ShiftRight",
        0x36,
        false,
        0xA1,
        "`Shift` or `⇧`. Right side.",
    ),
    // ── Bottom row ────────────────────────────────────────────────────────────
    (
        "ControlLeft",
        0x1D,
        false,
        0xA2,
        "`Control` or `⌃`. Left side.",
    ),
    (
        "MetaLeft",
        0x5B,
        true,
        0x5B,
        "`Meta`, `⊞` Win, or `⌘`. Left side.",
    ),
    (
        "AltLeft",
        0x38,
        false,
        0xA4,
        "`Alt` or `⌥`. Left side. Labeled `Option` on Apple keyboards.",
    ),
    ("Space", 0x39, false, 0x20, "` ` (space bar)"),
    (
        "AltRight",
        0x38,
        true,
        0xA5,
        "`Alt` or `⌥`. Right side. Labeled `AltGr` on many keyboard layouts.",
    ),
    (
        "MetaRight",
        0x5C,
        true,
        0x5C,
        "`Meta`, `⊞` Win, or `⌘`. Right side.",
    ),
    (
        "ContextMenu",
        0x5D,
        true,
        0x5D,
        "Context-menu key. Opens context menus. Labeled `☰` or `▤`.",
    ),
    (
        "ControlRight",
        0x1D,
        true,
        0xA3,
        "`Control` or `⌃`. Right side.",
    ),
    // ── System cluster ────────────────────────────────────────────────────────
    (
        "PrintScreen",
        0x37,
        true,
        0x2C,
        "`PrtScr SysRq`. Extended (E0+0x37).",
    ),
    ("ScrollLock", 0x46, false, 0x91, "`Scroll Lock`"),
    // Pause/Break uses an E1-prefix sequence that KEYEVENTF_SCANCODE cannot represent.
    // windows.rs sends it via send_vk_event(0x13) instead; no scan code is stored here.
    (
        "Pause",
        0,
        false,
        0x13,
        "`Pause Break`. Sent via virtual key because the PS/2 scan code is an E1-prefix sequence not representable with `KEYEVENTF_SCANCODE`.",
    ),
    // ── Navigation cluster ────────────────────────────────────────────────────
    (
        "Insert",
        0x52,
        true,
        0x2D,
        "`Insert` or `Ins`. Also `Help` on Apple keyboards.",
    ),
    ("Home", 0x47, true, 0x24, "`Home`"),
    ("PageUp", 0x49, true, 0x21, "`Page Up` or `PgUp`"),
    (
        "Delete",
        0x53,
        true,
        0x2E,
        "`Delete` or `Del`. Forward delete.",
    ),
    ("End", 0x4F, true, 0x23, "`End`"),
    ("PageDown", 0x51, true, 0x22, "`Page Down` or `PgDn`"),
    // ── Arrow keys ────────────────────────────────────────────────────────────
    ("ArrowUp", 0x48, true, 0x26, "`↑` Arrow Up"),
    ("ArrowLeft", 0x4B, true, 0x25, "`←` Arrow Left"),
    ("ArrowDown", 0x50, true, 0x28, "`↓` Arrow Down"),
    ("ArrowRight", 0x4D, true, 0x27, "`→` Arrow Right"),
    // ── Numpad ────────────────────────────────────────────────────────────────
    (
        "NumLock",
        0x45,
        false,
        0x90,
        "`Num Lock`. Clear on Apple keyboards.",
    ),
    (
        "NumpadDivide",
        0x35,
        true,
        0x6F,
        "`/` on the numeric keypad. Extended (E0+0x35).",
    ),
    (
        "NumpadMultiply",
        0x37,
        false,
        0x6A,
        "`*` on the numeric keypad.",
    ),
    (
        "NumpadSubtract",
        0x4A,
        false,
        0x6D,
        "`-` on the numeric keypad.",
    ),
    ("NumpadAdd", 0x4E, false, 0x6B, "`+` on the numeric keypad."),
    // NumpadEnter: same scan byte as Enter (0x1C) but distinguished by the E0 extended prefix.
    (
        "NumpadEnter",
        0x1C,
        true,
        0,
        "`Enter` on the numeric keypad. Same scan byte as `Enter` (0x1C), distinguished by the E0 extended prefix.",
    ),
    (
        "NumpadDecimal",
        0x53,
        false,
        0x6E,
        "`. Del`. Decimal separator on the numeric keypad. The character varies by locale (e.g. `,` in some European locales).",
    ),
    (
        "Numpad0",
        0x52,
        false,
        0x60,
        "`0 Ins` on the numeric keypad.",
    ),
    (
        "Numpad1",
        0x4F,
        false,
        0x61,
        "`1 End` on the numeric keypad.",
    ),
    ("Numpad2", 0x50, false, 0x62, "`2 ↓` on the numeric keypad."),
    (
        "Numpad3",
        0x51,
        false,
        0x63,
        "`3 PgDn` on the numeric keypad.",
    ),
    ("Numpad4", 0x4B, false, 0x64, "`4 ←` on the numeric keypad."),
    ("Numpad5", 0x4C, false, 0x65, "`5` on the numeric keypad."),
    ("Numpad6", 0x4D, false, 0x66, "`6 →` on the numeric keypad."),
    (
        "Numpad7",
        0x47,
        false,
        0x67,
        "`7 Home` on the numeric keypad.",
    ),
    ("Numpad8", 0x48, false, 0x68, "`8 ↑` on the numeric keypad."),
    (
        "Numpad9",
        0x49,
        false,
        0x69,
        "`9 PgUp` on the numeric keypad.",
    ),
    // Japanese-layout numpad comma key (scan 0x7E). Rare; no canonical VK on non-JP systems.
    (
        "NumpadComma",
        0x7E,
        false,
        0,
        "`,` on the numeric keypad. Present on some Japanese keyboards instead of `NumpadDecimal`.",
    ),
    // Apple extended-keyboard numpad equals. No standard PS/2 scan code or Windows VK.
    (
        "NumpadEqual",
        0,
        false,
        0,
        "`=` on the numeric keypad. Found on Apple keyboards.",
    ),
    // ── Media / audio keys ────────────────────────────────────────────────────
    // No universal PS/2 scan codes; resolved at runtime via MapVirtualKeyW or direct VK send.
    ("AudioVolumeMute", 0, false, 0xAD, "Volume mute key."),
    ("AudioVolumeDown", 0, false, 0xAE, "Volume down key."),
    ("AudioVolumeUp", 0, false, 0xAF, "Volume up key."),
    ("MediaTrackNext", 0, false, 0xB0, "Media next-track key."),
    (
        "MediaTrackPrevious",
        0,
        false,
        0xB1,
        "Media previous-track key.",
    ),
    ("MediaStop", 0, false, 0xB2, "Media stop key."),
    ("MediaPlayPause", 0, false, 0xB3, "Media play/pause key."),
    // ── Browser keys ──────────────────────────────────────────────────────────
    ("BrowserBack", 0, false, 0xA6, "Browser Back key."),
    ("BrowserForward", 0, false, 0xA7, "Browser Forward key."),
    ("BrowserRefresh", 0, false, 0xA8, "Browser Refresh key."),
    ("BrowserStop", 0, false, 0xA9, "Browser Stop key."),
    ("BrowserSearch", 0, false, 0xAA, "Browser Search key."),
    ("BrowserFavorites", 0, false, 0xAB, "Browser Favorites key."),
    ("BrowserHome", 0, false, 0xAC, "Browser Home key."),
    // ── Launch keys ───────────────────────────────────────────────────────────
    (
        "LaunchMail",
        0,
        false,
        0xB4,
        "Launch default mail application.",
    ),
    ("LaunchApp1", 0, false, 0xB6, "Launch Application 1."),
    ("LaunchApp2", 0, false, 0xB7, "Launch Application 2."),
    // ── Gamepad buttons (Windows UWP virtual keys; no PS/2 scan codes) ────────
    ("GamepadA", 0, false, 0xC3, "Gamepad `A` button."),
    ("GamepadB", 0, false, 0xC4, "Gamepad `B` button."),
    ("GamepadX", 0, false, 0xC5, "Gamepad `X` button."),
    ("GamepadY", 0, false, 0xC6, "Gamepad `Y` button."),
    (
        "GamepadRightShoulder",
        0,
        false,
        0xC7,
        "Gamepad right shoulder button (RB).",
    ),
    (
        "GamepadLeftShoulder",
        0,
        false,
        0xC8,
        "Gamepad left shoulder button (LB).",
    ),
    (
        "GamepadLeftTrigger",
        0,
        false,
        0xC9,
        "Gamepad left trigger (LT).",
    ),
    (
        "GamepadRightTrigger",
        0,
        false,
        0xCA,
        "Gamepad right trigger (RT).",
    ),
    ("GamepadDpadUp", 0, false, 0xCB, "Gamepad D-pad up."),
    ("GamepadDpadDown", 0, false, 0xCC, "Gamepad D-pad down."),
    ("GamepadDpadLeft", 0, false, 0xCD, "Gamepad D-pad left."),
    ("GamepadDpadRight", 0, false, 0xCE, "Gamepad D-pad right."),
    (
        "GamepadMenu",
        0,
        false,
        0xCF,
        "Gamepad Menu / Start button.",
    ),
    ("GamepadView", 0, false, 0xD0, "Gamepad View / Back button."),
    (
        "GamepadLeftThumbstickButton",
        0,
        false,
        0xD1,
        "Gamepad left thumbstick click (L3).",
    ),
    (
        "GamepadRightThumbstickButton",
        0,
        false,
        0xD2,
        "Gamepad right thumbstick click (R3).",
    ),
    (
        "GamepadLeftThumbstickUp",
        0,
        false,
        0xD3,
        "Gamepad left thumbstick — up direction.",
    ),
    (
        "GamepadLeftThumbstickDown",
        0,
        false,
        0xD4,
        "Gamepad left thumbstick — down direction.",
    ),
    (
        "GamepadLeftThumbstickRight",
        0,
        false,
        0xD5,
        "Gamepad left thumbstick — right direction.",
    ),
    (
        "GamepadLeftThumbstickLeft",
        0,
        false,
        0xD6,
        "Gamepad left thumbstick — left direction.",
    ),
    (
        "GamepadRightThumbstickUp",
        0,
        false,
        0xD7,
        "Gamepad right thumbstick — up direction.",
    ),
    (
        "GamepadRightThumbstickDown",
        0,
        false,
        0xD8,
        "Gamepad right thumbstick — down direction.",
    ),
    (
        "GamepadRightThumbstickRight",
        0,
        false,
        0xD9,
        "Gamepad right thumbstick — right direction.",
    ),
    (
        "GamepadRightThumbstickLeft",
        0,
        false,
        0xDA,
        "Gamepad right thumbstick — left direction.",
    ),
    // ── Miscellaneous ─────────────────────────────────────────────────────────
    ("Sleep", 0, false, 0x5F, "System sleep key."),
];

/// First variant name of each keyboard section — a blank line is emitted before
/// each of these in the generated enum for readability.
const GROUP_STARTS: &[&str] = &[
    "Escape",
    "F1",
    "F13",
    "Backquote",
    "Tab",
    "CapsLock",
    "ShiftLeft",
    "ControlLeft",
    "PrintScreen",
    "Insert",
    "ArrowUp",
    "NumLock",
    "AudioVolumeMute",
    "BrowserBack",
    "LaunchMail",
    "GamepadA",
    "Sleep",
];

fn main() {
    println!("cargo:rerun-if-changed=build.rs");

    let out_dir = std::env::var("OUT_DIR").expect("OUT_DIR not set");
    let out = std::path::Path::new(&out_dir);

    generate_key_enum(&out.join("key_enum.rs"));
    generate_windows(&out.join("key_mapping.rs"));
}

fn generate_key_enum(dest: &std::path::Path) {
    let mut variants = String::new();

    for &(name, _scan, _ext, _vk, doc) in KEY_TABLE {
        if GROUP_STARTS.contains(&name) {
            variants.push('\n');
        }
        for line in doc.lines() {
            variants.push_str(&format!("    /// {line}\n"));
        }
        variants.push_str(&format!("    {name},\n"));
    }

    let content = format!(
        r#"// AUTO-GENERATED by build.rs — do not edit by hand.

/// Keyboard key, identified by **physical position**.
///
/// Variant names follow the [W3C UIEvents KeyboardEvent.code specification](https://www.w3.org/TR/uievents-code/).
/// See the [keyboard layout diagrams](https://www.w3.org/TR/uievents-code/#keyboard-key-codes)
/// for a visual reference of which physical key each variant represents.
///
/// For keys that have no named variant, use [`Key::Vk`] as an escape hatch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Key {{{variants}
    /// Escape hatch: a raw Windows Virtual Key code.
    ///
    /// Use when no named variant exists for the key you need.
    /// The scan code is resolved at runtime via `MapVirtualKeyW`.
    Vk(u32),
}}
"#
    );

    std::fs::write(dest, content).expect("failed to write key_enum.rs");
}

fn generate_windows(dest: &std::path::Path) {
    let mut scan_arms = String::new(); // generated_key_to_scan: hardcoded scan variants
    let mut vk_arms = String::new(); // generated_key_vk: no-scan variants with VK
    let mut from_vk_arms = String::new(); // key_from_vk: VK → Key
    let mut test_cases = String::new(); // round-trip tests

    // Keys whose MAPVK_VSC_TO_VK result is stable across all keyboard layouts.
    // OEM/punctuation keys (Backquote, Minus, Equal, brackets, etc.) and modifier keys
    // are excluded because their VK code varies by locale (AZERTY, QWERTZ, etc.) or
    // because MAPVK_VSC_TO_VK returns the unsided generic VK (VK_SHIFT, not VK_LSHIFT).
    const ROUNDTRIP_ALLOW: &[&str] = &[
        "Escape",
        "F1",
        "F2",
        "F3",
        "F4",
        "F5",
        "F6",
        "F7",
        "F8",
        "F9",
        "F10",
        "F11",
        "F12",
        "Tab",
        "Backspace",
        "Enter",
        "Space",
        "CapsLock",
        "NumLock",
        "ScrollLock",
    ];

    // Track seen VK codes so we don't emit duplicate key_from_vk arms.
    let mut seen_vk = std::collections::HashSet::<u32>::new();

    for &(name, scan, is_extended, vk, _doc) in KEY_TABLE {
        if scan != 0 {
            // Emit hardcoded scan arm.
            scan_arms.push_str(&format!(
                "        Key::{name} => Some(({scan:#06x}, {is_extended})),\n"
            ));

            // Round-trip test: non-extended, known VK, in the stable allow-list.
            if !is_extended && vk != 0 && ROUNDTRIP_ALLOW.contains(&name) {
                test_cases.push_str(&format!(
                    "        assert_eq!(\n\
                     \t\tunsafe {{ MapVirtualKeyW({scan:#06x}, MAPVK_VSC_TO_VK) }},\n\
                     \t\t{vk:#010x},\n\
                     \t\t\"round-trip failed for Key::{name}\"\n\
                     \t);\n"
                ));
            }
        } else if vk != 0 {
            // No hardcoded scan; emit VK arm for runtime MapVirtualKeyW lookup.
            vk_arms.push_str(&format!("        Key::{name} => Some({vk:#010x}),\n"));
        }

        // key_from_vk: first entry wins for any given VK code.
        if vk != 0 && seen_vk.insert(vk) {
            from_vk_arms.push_str(&format!("        {vk:#010x} => Some(Key::{name}),\n"));
        }
    }

    let content = format!(
        r#"// AUTO-GENERATED by build.rs — do not edit by hand.

/// Returns the (scan_code, is_extended) pair for a key with a hardcoded PS/2 scan code.
///
/// Returns `None` for keys without a standard scan code (F13–F24, media keys, etc.)
/// and for unrecognised variants — use [`generated_key_vk`] as the next fallback.
/// `Key::Vk(vk)` is resolved here via a runtime `MapVirtualKeyW` call.
fn generated_key_to_scan(key: &Key) -> Option<(u16, bool)> {{
    match key {{
{scan_arms}
        Key::Vk(vk) => {{
            let raw = unsafe {{ MapVirtualKeyW(*vk, MAPVK_VK_TO_VSC_EX) }};
            if raw == 0 {{ return None; }}
            Some(((raw & 0xFF) as u16, (raw >> 8) == 0xE0))
        }}
        _ => None,
    }}
}}

/// Returns the Windows Virtual Key code for keys that have no hardcoded PS/2 scan code.
///
/// The caller should resolve this to a scan code via `MapVirtualKeyW` at runtime,
/// falling back to a direct VK send if that returns 0.
fn generated_key_vk(key: &Key) -> Option<u32> {{
    match key {{
{vk_arms}
        _ => None,
    }}
}}

/// Returns the named [`Key`] for a Windows Virtual Key code, if one exists.
///
/// **Keyboard-layout caveat:** VK codes for OEM/punctuation keys (`Backquote`, `Minus`,
/// `Equal`, `BracketLeft`, `BracketRight`, `Backslash`, `Semicolon`, `Quote`, `Comma`,
/// `Period`, `Slash`, `IntlBackslash`) are the US ANSI values. On non-US keyboard layouts
/// (AZERTY, QWERTZ, etc.) the same physical key has a different VK code, so this function
/// will not return the expected variant for those keys. For unambiguous physical-key
/// addressing use [`Key`] variants directly with their scan codes. For VK codes obtained
/// from the OS on a non-US layout, consider using `Key::Vk(vk)` as an escape hatch.
///
/// Keys without a named variant (and keys without a canonical Windows VK code) return `None`.
pub fn key_from_vk(vk: u32) -> Option<Key> {{
    match vk {{
{from_vk_arms}
        _ => None,
    }}
}}

#[cfg(test)]
mod generated_roundtrip_tests {{
    use super::*;
    use windows::Win32::UI::Input::KeyboardAndMouse::{{MapVirtualKeyW, MAPVK_VSC_TO_VK}};

    #[test]
    fn roundtrip_scan_codes() {{
{test_cases}
    }}
}}
"#
    );

    std::fs::write(dest, content).expect("failed to write key_mapping.rs");
}
