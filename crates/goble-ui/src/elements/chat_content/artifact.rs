//! The document a completed assistant turn created.
//!
//! The card that closes a turn reads this: a real `.goble` Markdown file the
//! turn wrote, with the title the app discovered from its first heading and the
//! opening prose it stripped from the Markdown source. The renderer never reads
//! the file itself, so the app owns discovery and this is the one value the
//! transcript needs.

/// One artifact created by an assistant turn, ready for its closing card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChatArtifact {
    /// The absolute path of the real file on disk. Clicking the card opens it
    /// through the same action the Artifacts list uses.
    pub path: String,
    /// The first Markdown heading, or the file name when the document has none.
    pub title: String,
    /// The document's opening prose with Markdown syntax removed. Empty when the
    /// document opens with a heading and holds no body text.
    pub preview: String,
}

impl ChatArtifact {
    pub fn new(
        path: impl Into<String>,
        title: impl Into<String>,
        preview: impl Into<String>,
    ) -> Self {
        Self {
            path: path.into(),
            title: title.into(),
            preview: preview.into(),
        }
    }
}
