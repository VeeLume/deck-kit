use deck_core::settings::{ActionSettings, Settings};
use serde_json::json;

#[derive(ActionSettings, Debug, PartialEq)]
struct LightSettings {
    light_id: String,
    #[setting(default = 100)]
    brightness: u32,
    #[setting(default = "on")]
    mode: String,
    fade: bool,
    #[setting(rename = "iconFile")]
    icon: Option<String>,
    #[setting(skip)]
    cached: Option<u8>,
}

fn settings(v: serde_json::Value) -> Settings {
    Settings::new(v.as_object().cloned().unwrap())
}

#[test]
fn missing_values_take_defaults() {
    let s: LightSettings = settings(json!({})).parse();
    assert_eq!(
        s,
        LightSettings {
            light_id: String::new(),
            brightness: 100,
            mode: "on".into(),
            fade: false,
            icon: None,
            cached: None,
        }
    );
}

#[test]
fn keys_are_camel_case_or_renamed() {
    let s: LightSettings = settings(json!({ "lightId": "kitchen", "iconFile": "a.png" })).parse();
    assert_eq!(s.light_id, "kitchen");
    assert_eq!(s.icon.as_deref(), Some("a.png"));

    // The Rust names are not keys.
    let s: LightSettings = settings(json!({ "light_id": "kitchen", "icon": "a.png" })).parse();
    assert_eq!(s.light_id, "");
    assert_eq!(s.icon, None);
}

#[test]
fn reads_loose_encodings() {
    // Property inspectors send numbers and booleans as strings; sliders send floats.
    let s: LightSettings =
        settings(json!({ "brightness": "40", "mode": "off", "fade": "true" })).parse();
    assert_eq!(s.brightness, 40);
    assert_eq!(s.mode, "off");
    assert!(s.fade);

    let s: LightSettings = settings(json!({ "brightness": 55.0 })).parse();
    assert_eq!(s.brightness, 55);

    // Malformed falls back to the default instead of failing the whole struct.
    let s: LightSettings = settings(json!({ "brightness": "lots", "cached": 3 })).parse();
    assert_eq!(s.brightness, 100);
    assert_eq!(s.cached, None);
}
