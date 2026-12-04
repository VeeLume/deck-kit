// capability/widget_types/ops.rs — the operations of the `widget-type-provider` kind, the
// `widget-types` host API's arguments, and their wire DTOs.
//!
//! Mirrors the protocol's `WidgetTypeProviderDtos` and `WidgetTypesInvokeArguments` (C#).

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

use super::WidgetType;
use crate::capability::actions::VisibleWhen;
use crate::capability::actions::ops::ChoiceOption;

// ---- a widget's stored flows ------------------------------------------------------------

/// The data key Macro Deck keeps a widget's flows under, and the flow editor writes.
pub(crate) const FLOWS_KEY: &str = "flows";

/// One stored flow, as far as this crate reads it (`ActionFlow`: its trigger and blocks).
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct StoredFlow {
    trigger_type: Option<String>,
    /// Blocks are read one by one: a block that is not an object counts as disabled.
    children: Vec<Value>,
}

/// One block of a flow, as far as this crate reads it.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
struct FlowBlock {
    disabled: bool,
}

impl StoredFlow {
    pub(crate) fn trigger(&self) -> FlowTrigger {
        self.trigger_type
            .as_deref()
            .map(FlowTrigger::parse)
            .unwrap_or(FlowTrigger::Other)
    }

    /// Whether at least one block would run (`IsEnabledBlock`).
    pub(crate) fn has_enabled_block(&self) -> bool {
        self.children
            .iter()
            .filter(|block| block.is_object())
            .filter_map(|block| FlowBlock::deserialize(block).ok())
            .any(|block| !block.disabled)
    }
}

/// A flow's trigger (`WidgetTriggerTypes`), compared without case as Macro Deck does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FlowTrigger {
    ShortPress,
    LongPress,
    TouchStart,
    TouchEnd,
    DoublePress,
    /// An event trigger, or one this crate does not know.
    Other,
}

impl FlowTrigger {
    fn parse(text: &str) -> Self {
        [
            ("onShortPress", Self::ShortPress),
            ("onLongPress", Self::LongPress),
            ("onTouchStart", Self::TouchStart),
            ("onTouchEnd", Self::TouchEnd),
            ("onDoublePress", Self::DoublePress),
        ]
        .into_iter()
        .find(|(name, _)| name.eq_ignore_ascii_case(text))
        .map_or(Self::Other, |(_, trigger)| trigger)
    }

    /// A trigger whose flow makes Macro Deck advertise presses and run them: not Double
    /// Tap, which hardware decks never send to a provider's tile.
    pub(crate) fn is_press(self) -> bool {
        matches!(
            self,
            Self::ShortPress | Self::LongPress | Self::TouchStart | Self::TouchEnd
        )
    }
}

// ---- the configuration form (`widget-config`), on the wire --------------------------

/// The configuration node types this crate builds (`UiConfigPrimitives`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum ConfigNode {
    WidgetConfiguration,
    WidgetProperties,
    WidgetEditor,
    String,
    Number,
    Boolean,
    Password,
    Secret,
    Url,
    Choice,
    DynamicChoice,
    Color,
    File,
    Folder,
    Icon,
    Image,
    ActionsListEditor,
}

impl ConfigNode {
    /// The node type as a tree carries it.
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::WidgetConfiguration => "widget-configuration",
            Self::WidgetProperties => "widget-properties",
            Self::WidgetEditor => "widget-editor",
            Self::String => "string",
            Self::Number => "number",
            Self::Boolean => "boolean",
            Self::Password => "password",
            Self::Secret => "secret",
            Self::Url => "url",
            Self::Choice => "choice",
            Self::DynamicChoice => "dynamic-choice",
            Self::Color => "color",
            Self::File => "file",
            Self::Folder => "folder",
            Self::Icon => "icon",
            Self::Image => "image",
            Self::ActionsListEditor => "actions-list-editor",
        }
    }
}

/// An input's properties (`UiConfigProperties`); absent ones are left out. `value` is the
/// value the input shows: the editor rebuilds its draft from it.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct InputProps {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub placeholder: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default_value: Option<Value>,
    #[serde(skip_serializing_if = "is_false")]
    pub required: bool,
    #[serde(skip_serializing_if = "is_false")]
    pub multiline: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max: Option<f64>,
    #[serde(skip_serializing_if = "is_false")]
    pub show_slider: bool,
    #[serde(skip_serializing_if = "is_false")]
    pub searchable: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub visible_when: Option<VisibleWhen>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub options: Option<Vec<ChoiceOption>>,
    /// The flow editor offers to run a flow.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub can_run: Option<bool>,
}

/// What a change to an input sets (`set-properties`); `None` fields stay as they are.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct InputUpdate {
    /// `Some(Value::Null)` clears the input.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub options: Option<Vec<ChoiceOption>>,
}

/// A widget type's `DataSchema` (JSON Schema), only the parts this crate writes.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub(crate) struct Schema {
    /// `None` accepts any type (an icon reference is a string or an object).
    #[serde(rename = "type", skip_serializing_if = "Option::is_none")]
    pub ty: Option<SchemaType>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub minimum: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub maximum: Option<f64>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub properties: BTreeMap<String, Schema>,
}

impl Schema {
    pub(crate) fn of(ty: SchemaType) -> Self {
        Self {
            ty: Some(ty),
            minimum: None,
            maximum: None,
            properties: BTreeMap::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum SchemaType {
    Object,
    String,
    Number,
    Boolean,
    Array,
}

fn is_false(b: &bool) -> bool {
    !*b
}

pub(crate) const KIND: &str = "widget-type-provider";
pub(crate) const VERSION: i32 = 1;

/// One `widget-type-provider/<operation>` call.
#[derive(Debug, Deserialize)]
#[serde(tag = "operation")]
pub(crate) enum WidgetTypeOp {
    /// The provider's name and catalogue, whichever local id was asked.
    #[serde(rename = "describe")]
    Describe,
    /// The catalogue on its own, read again after a reconnect.
    #[serde(rename = "widget-types")]
    WidgetTypes,
    #[serde(other)]
    Unsupported,
}

/// `WidgetTypeProviderDescribePayload`.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DescribeResult {
    pub provider_name: String,
    pub widget_types: Vec<WidgetType>,
}

/// `WidgetTypeProviderWidgetTypesResult`.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WidgetTypesResult {
    pub widget_types: Vec<WidgetType>,
}

/// `WidgetTypesRegisterArguments`.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RegisterArguments<'a> {
    pub widget_type: &'a WidgetType,
}

/// `WidgetsGetDataArguments` (the `widgets` host API).
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct GetDataArguments<'a> {
    pub widget_id: &'a str,
}

/// `WidgetTypesUnregisterArguments`.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct UnregisterArguments<'a> {
    /// The local id.
    pub widget_type_id: &'a str,
}
