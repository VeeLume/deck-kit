// capability/ui/style.rs — ready-made, default-styled nodes for dialogs.
//!
//! What a plugin needs most in a dialog: a heading, some text, a list of choices and a
//! quiet pressable line. Each is an ordinary [`UiNode`] with sizes and colours that look
//! right in Macro Deck's dialog and follow its theme, so any of them can still be changed
//! with the usual setters (`.size(..)`, `.background(..)`, `.prop(..)`).
//!
//! Colours: text uses the theme's roles, which repaint for the light and the dark theme. A
//! button's face has to be a literal colour (without one it takes the accent), so choices
//! use a translucent grey, which sits on either theme's background.

use super::tree::{Length, TextRole, TextWeight, UiNode};
use super::vocab::UiEventKind;

/// The face of a choice: 15 % grey, visible on both the dark and the light theme. A reader
/// that predates eight-digit colours draws its accent instead.
pub const CHOICE_FACE: &str = "#80808026";

/// Sizes, as fractions of the dialog's smaller side.
pub mod sizes {
    use super::Length;

    pub const HEADING: Length = Length::basis(0.042);
    pub const BODY: Length = Length::basis(0.032);
    pub const TITLE: Length = Length::basis(0.034);
    pub const DETAIL: Length = Length::basis(0.027);
    /// Around the dialog's content, so nothing touches its frame.
    pub const DIALOG_PADDING: Length = Length::basis(0.04);
    /// Between the parts of a dialog.
    pub const SECTION_GAP: Length = Length::basis(0.03);
    /// Between choices.
    pub const CHOICE_GAP: Length = Length::basis(0.012);
    /// Inside a choice, and before a link's text, so both line up.
    pub const CHOICE_PADDING: Length = Length::basis(0.024);
    /// Between a choice's title and its detail.
    pub const LINE_GAP: Length = Length::basis(0.006);
}

impl UiNode {
    /// The root of a dialog: its parts one under the other, spaced apart, with a margin
    /// to the dialog's frame.
    pub fn dialog(key: impl Into<String>) -> Self {
        Self::stack(key)
            .padding(sizes::DIALOG_PADDING)
            .gap(sizes::SECTION_GAP)
    }

    /// A heading inside the dialog (Macro Deck already draws the modal's title above it).
    pub fn heading(key: impl Into<String>, text: impl Into<String>) -> Self {
        Self::text(key, text)
            .size(sizes::HEADING)
            .weight(TextWeight::Semibold)
    }

    /// A paragraph: wraps across lines.
    pub fn body(key: impl Into<String>, text: impl Into<String>) -> Self {
        Self::text(key, text).size(sizes::BODY).wrap()
    }

    /// A line of supporting detail, in the theme's secondary colour.
    pub fn caption(key: impl Into<String>, text: impl Into<String>) -> Self {
        Self::text(key, text)
            .size(sizes::DETAIL)
            .role(TextRole::Secondary)
            .wrap()
    }

    /// A scrolling list of [`choice`](Self::choice)s.
    pub fn choices(key: impl Into<String>) -> Self {
        Self::list(key).gap(sizes::CHOICE_GAP)
    }

    /// One choice: a padded row whose press settles the dialog with `key` (the answer).
    /// Its title is the child `title`; add a second line with [`detail`](Self::detail).
    pub fn choice(key: impl Into<String>, title: impl Into<String>) -> Self {
        let key = key.into();
        Self::button(key.clone())
            .answer(key)
            .background(CHOICE_FACE)
            .padding(sizes::CHOICE_PADDING)
            .gap(sizes::LINE_GAP)
            .child(
                Self::text("title", title)
                    .size(sizes::TITLE)
                    .weight(TextWeight::Medium)
                    .no_shadow(),
            )
    }

    /// Add a line of secondary text (the child `detail`), for example under a
    /// [`choice`](Self::choice)'s title.
    pub fn detail(self, text: impl Into<String>) -> Self {
        self.child(
            Self::text("detail", text)
                .size(sizes::DETAIL)
                .role(TextRole::Secondary)
                .no_shadow(),
        )
    }

    /// Pressable secondary text without a face (a "more options" or "help" line), indented
    /// like a choice's title. Its press reaches the view's `event`; the text is the child
    /// `text`.
    pub fn link(key: impl Into<String>, text: impl Into<String>) -> Self {
        Self::button(key)
            .background("transparent")
            .padding(sizes::CHOICE_PADDING)
            .on(UiEventKind::Press)
            .child(
                Self::text("text", text)
                    .size(sizes::DETAIL)
                    .role(TextRole::Secondary)
                    .no_shadow(),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_choice_answers_with_its_key_and_has_a_quiet_face() {
        let node = UiNode::choices("lights")
            .child(UiNode::choice("kitchen", "Kitchen").detail("Off"))
            .to_wire(None)
            .unwrap();
        let row = &node["children"][0];
        assert_eq!(row["id"], "lights.kitchen");
        assert_eq!(row["properties"]["answer"], "kitchen");
        assert_eq!(row["properties"]["events"], json!(["press"]), "on the wire");
        assert_eq!(row["properties"]["background"], CHOICE_FACE);
        assert_eq!(row["children"][0]["id"], "lights.kitchen.title");
        assert_eq!(row["children"][1]["properties"]["role"], "secondary");
    }

    #[test]
    fn a_link_reacts_without_answering() {
        let link = UiNode::link("hint", "Not listed?");
        assert!(link.properties().get("answer").is_none());
        assert_eq!(link.properties()["background"], "transparent");
        assert_eq!(link.child_nodes()[0].key(), "text");
    }

    #[test]
    fn defaults_can_be_overridden() {
        let node = UiNode::heading("h", "Hi").size(Length::basis(0.1));
        assert_eq!(node.properties()["size"], json!({ "basis": 0.1 }));
    }
}
