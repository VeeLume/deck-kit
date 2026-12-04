use macrodeck_lib::{ActionParams, Param, settings::ActionSettings};
use serde_json::{Value, json};

#[derive(ActionSettings, ActionParams)]
#[allow(dead_code)]
struct LightSettings {
    #[param(label = "Light", dynamic, searchable, required)]
    light_id: String,
    #[param(slider(min = 0, max = 100))]
    #[setting(default = 100)]
    brightness: u32,
    #[param(label = "Mode", choices("on" = "On", "off" = "Off"))]
    #[setting(default = "on")]
    mode: String,
    #[param(only_when("mode", "on"))]
    fade: bool,
    #[param(file, placeholder = "icon.png", description = "Shown on the button")]
    #[setting(rename = "iconFile")]
    icon: Option<String>,
    retries: u8,
    #[setting(skip)]
    cached: Option<u8>,
}

fn wire(p: &Param) -> Value {
    serde_json::to_value(p).unwrap()
}

#[test]
fn one_param_per_field_with_the_settings_keys() {
    let p: Vec<Value> = LightSettings::params().iter().map(wire).collect();
    let names: Vec<_> = p.iter().map(|p| p["name"].as_str().unwrap()).collect();
    // Same keys `ActionSettings` reads; the skipped field has no parameter.
    assert_eq!(
        names,
        [
            "lightId",
            "brightness",
            "mode",
            "fade",
            "iconFile",
            "retries"
        ]
    );
}

#[test]
fn editors_and_options_reach_the_wire() {
    let p: Vec<Value> = LightSettings::params().iter().map(wire).collect();

    assert_eq!(
        p[0],
        json!({
            "name": "lightId", "type": "DynamicChoice", "label": "Light",
            "dynamicOptions": true, "required": true, "searchable": true,
        })
    );

    assert_eq!(p[1]["type"], "Number");
    assert_eq!(p[1]["showSlider"], true);
    assert_eq!(p[1]["label"], "Brightness"); // humanized field name
    assert_eq!((&p[1]["min"], &p[1]["max"]), (&json!(0.0), &json!(100.0)));
    assert_eq!(p[1]["defaultValue"], 100);

    assert_eq!(p[2]["type"], "Choice");
    assert_eq!(
        p[2]["options"][1],
        json!({ "value": "off", "label": "Off" })
    );
    assert_eq!(p[2]["defaultValue"], "on");

    // No editor named: the field type picks it.
    assert_eq!(p[3]["type"], "Boolean");
    assert_eq!(
        p[3]["visibleWhen"],
        json!({ "parameterName": "mode", "values": ["on"] })
    );

    assert_eq!(p[4]["type"], "File");
    assert_eq!(p[4]["placeholder"], "icon.png");
    assert_eq!(p[4]["description"], "Shown on the button");

    assert_eq!(p[5]["type"], "Number");
}

#[derive(ActionSettings, ActionParams)]
#[allow(dead_code)]
struct FaceSettings {
    #[param(icon, label = "Icon")]
    icon: String,
    #[param(image)]
    picture: String,
}

#[test]
fn icon_and_image_editors() {
    let p: Vec<Value> = FaceSettings::params().iter().map(wire).collect();
    assert_eq!(p[0]["type"], "Icon");
    assert_eq!(p[1]["type"], "Image");
}
