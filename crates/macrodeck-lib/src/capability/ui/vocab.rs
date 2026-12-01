// capability/ui/vocab.rs — the open vocabularies of Macro Deck UI as types: surface kinds,
// session modes, component events and configuration entry points.
//!
//! Each is open on the wire (a newer host or client may send a value this crate does not
//! know), so each enum has the values the crate acts on plus `Other(String)`, and travels as
//! the plain string. Code matches on variants, never on text.

use serde::{Deserialize, Serialize};

/// An enum over known wire strings with an `Other` catch-all, serialized as the string.
macro_rules! open_vocab {
    ($(#[$meta:meta])* $name:ident { $($(#[$vmeta:meta])* $variant:ident = $text:literal),+ $(,)? }) => {
        $(#[$meta])*
        #[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
        #[serde(from = "String", into = "String")]
        pub enum $name {
            $($(#[$vmeta])* $variant,)+
            /// A value this crate does not know, kept as sent.
            Other(String),
        }

        impl $name {
            /// The wire string.
            pub fn as_str(&self) -> &str {
                match self {
                    $(Self::$variant => $text,)+
                    Self::Other(text) => text,
                }
            }
        }

        impl From<&str> for $name {
            fn from(text: &str) -> Self {
                match text {
                    $($text => Self::$variant,)+
                    other => Self::Other(other.to_string()),
                }
            }
        }

        impl From<String> for $name {
            fn from(text: String) -> Self {
                Self::from(text.as_str())
            }
        }

        impl From<$name> for String {
            fn from(value: $name) -> Self {
                value.as_str().to_string()
            }
        }

        impl std::fmt::Display for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(self.as_str())
            }
        }
    };
}

open_vocab! {
    /// What a session draws on (`UiSurfaceKinds`).
    SurfaceKind {
        /// A modal dialog an action or a view opened.
        Dialog = "dialog",
        /// A tile on a deck.
        Widget = "widget",
        /// A widget in the editor (draft data), or with `sample` the picker card.
        Preview = "preview",
        /// A configuration form; [`UiSurface::entry_point`](super::UiSurface::entry_point) says which.
        Config = "config",
        /// A page of the plugin's own in the Macro Deck app.
        Page = "page",
    }
}

open_vocab! {
    /// How a session is shared between clients (`UiSessionModes`).
    SessionMode {
        /// One client; the tree may carry what that person entered.
        Exclusive = "exclusive",
        /// Every client showing the surface sees the same tree.
        Shared = "shared",
    }
}

open_vocab! {
    /// A component event a node declares ([`UiNode::on`](super::UiNode::on)) and a client
    /// raises (`UiComponentEvents`, `UiConfigEvents`).
    UiEventKind {
        /// A completed press.
        Press = "press",
        /// The press began (also from a hardware key).
        PressStart = "press-start",
        /// The press ended, however it ended.
        PressEnd = "press-end",
        /// Still held after 600 ms.
        LongPress = "long-press",
        /// A second tap shortly after the first (never from a hardware deck).
        DoublePress = "double-press",
        /// An input's value changed: the new value is the event's data.
        Change = "change",
        /// A dynamic list opened.
        Open = "open",
        /// The user typed into a searchable list: the text is the event's data.
        Filter = "filter",
        /// The user asked a dynamic list to load again.
        Reload = "reload",
        /// A list reached its end.
        Reveal = "reveal",
        /// The flow editor asks to adopt an action as state or icon provider.
        Provide = "provide",
    }
}

open_vocab! {
    /// Which form a `config` surface is for (`UiConfigEntryPoints`).
    ConfigEntryPoint {
        /// A widget type's configuration: see [`UiSurface::is_widget_config_of`](super::UiSurface::is_widget_config_of).
        WidgetConfig = "widget-config",
        ActionConfig = "action-config",
        IntegrationConfig = "integration-config",
        FolderViewConfig = "folder-view-config",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn known_and_unknown_values_round_trip() {
        assert_eq!(UiEventKind::from("press-start"), UiEventKind::PressStart);
        assert_eq!(
            serde_json::to_value(UiEventKind::PressStart).unwrap(),
            json!("press-start")
        );
        let unknown: SurfaceKind = serde_json::from_value(json!("hologram")).unwrap();
        assert_eq!(unknown, SurfaceKind::Other("hologram".into()));
        assert_eq!(serde_json::to_value(&unknown).unwrap(), json!("hologram"));
        assert_eq!(ConfigEntryPoint::WidgetConfig.as_str(), "widget-config");
    }
}
