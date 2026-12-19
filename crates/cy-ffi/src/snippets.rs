//! Snippets as Swift sees them (FR-9.5): named groups of texts kept apart from the history.

use crate::engine::parse_id;
use crate::{SearchMode, SupercyEngine, SupercyError};

/// A group of snippets.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct SnippetGroup {
    /// Its id (hex).
    pub id: String,
    /// Its name.
    pub name: String,
    /// How many snippets it holds.
    pub count: u32,
}

/// One snippet.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct Snippet {
    /// Its id (hex).
    pub id: String,
    /// The group it is in (hex).
    pub group_id: String,
    /// A short name; empty when the text speaks for itself.
    pub title: String,
    /// The text pasted.
    pub text: String,
}

impl From<cy_engine::SnippetGroup> for SnippetGroup {
    fn from(group: cy_engine::SnippetGroup) -> Self {
        Self {
            id: group.id.to_string(),
            name: group.name,
            count: u32::try_from(group.count).unwrap_or(u32::MAX),
        }
    }
}

impl From<cy_engine::Snippet> for Snippet {
    fn from(snippet: cy_engine::Snippet) -> Self {
        Self {
            id: snippet.id.to_string(),
            group_id: snippet.group.to_string(),
            title: snippet.title,
            text: snippet.text,
        }
    }
}

fn position(value: u32) -> usize {
    usize::try_from(value).unwrap_or(usize::MAX)
}

#[uniffi::export]
#[allow(
    clippy::needless_pass_by_value,
    reason = "UniFFI hands over owned values"
)]
impl SupercyEngine {
    /// The snippet groups, in order.
    ///
    /// # Errors
    ///
    /// `Internal`.
    pub fn snippet_groups(&self) -> Result<Vec<SnippetGroup>, SupercyError> {
        Ok(self
            .engine()?
            .snippet_groups()
            .into_iter()
            .map(Into::into)
            .collect())
    }

    /// The snippets of a group, in order.
    ///
    /// # Errors
    ///
    /// `InvalidId`, `NotFound` or `Internal`.
    pub fn snippets(&self, group_id: String) -> Result<Vec<Snippet>, SupercyError> {
        let snippets = self.engine()?.snippets(parse_id(&group_id)?)?;
        Ok(snippets.into_iter().map(Into::into).collect())
    }

    /// Snippets matching `query` in their title or the beginning of their text, within
    /// `group_id` when given, at most `limit`; an empty query lists them all.
    ///
    /// # Errors
    ///
    /// `InvalidId` or `Internal`.
    pub fn search_snippets(
        &self,
        query: String,
        mode: SearchMode,
        group_id: Option<String>,
        limit: u32,
    ) -> Result<Vec<Snippet>, SupercyError> {
        let group = group_id.as_deref().map(parse_id).transpose()?;
        let found = self
            .engine()?
            .search_snippets(&query, mode.into(), group, position(limit));
        Ok(found.into_iter().map(Into::into).collect())
    }

    /// Adds a group at the end; returns its id.
    ///
    /// # Errors
    ///
    /// `InvalidSnippet` (empty or too long name, or too many groups) or `Internal`.
    pub fn create_snippet_group(&self, name: String) -> Result<String, SupercyError> {
        Ok(self.engine()?.create_snippet_group(&name)?.to_string())
    }

    /// Renames a group.
    ///
    /// # Errors
    ///
    /// `InvalidId`, `NotFound`, `InvalidSnippet` or `Internal`.
    pub fn rename_snippet_group(&self, id: String, name: String) -> Result<(), SupercyError> {
        Ok(self.engine()?.rename_snippet_group(parse_id(&id)?, &name)?)
    }

    /// Deletes a group with its snippets.
    ///
    /// # Errors
    ///
    /// `InvalidId`, `NotFound` or `Internal`.
    pub fn delete_snippet_group(&self, id: String) -> Result<(), SupercyError> {
        Ok(self.engine()?.delete_snippet_group(parse_id(&id)?)?)
    }

    /// Moves a group to place `to_index` (past the end means last).
    ///
    /// # Errors
    ///
    /// `InvalidId`, `NotFound` or `Internal`.
    pub fn move_snippet_group(&self, id: String, to_index: u32) -> Result<(), SupercyError> {
        Ok(self
            .engine()?
            .move_snippet_group(parse_id(&id)?, position(to_index))?)
    }

    /// Adds a snippet at the end of a group; returns its id.
    ///
    /// # Errors
    ///
    /// `InvalidId`, `NotFound`, `InvalidSnippet` (empty or too long, or too many) or `Internal`.
    pub fn add_snippet(
        &self,
        group_id: String,
        title: String,
        text: String,
    ) -> Result<String, SupercyError> {
        Ok(self
            .engine()?
            .add_snippet(parse_id(&group_id)?, &title, &text)?
            .to_string())
    }

    /// Changes a snippet's title and text.
    ///
    /// # Errors
    ///
    /// `InvalidId`, `NotFound`, `InvalidSnippet` or `Internal`.
    pub fn update_snippet(
        &self,
        id: String,
        title: String,
        text: String,
    ) -> Result<(), SupercyError> {
        Ok(self
            .engine()?
            .update_snippet(parse_id(&id)?, &title, &text)?)
    }

    /// Deletes a snippet.
    ///
    /// # Errors
    ///
    /// `InvalidId`, `NotFound` or `Internal`.
    pub fn delete_snippet(&self, id: String) -> Result<(), SupercyError> {
        Ok(self.engine()?.delete_snippet(parse_id(&id)?)?)
    }

    /// Moves a snippet to place `to_index` of a group (its own or another).
    ///
    /// # Errors
    ///
    /// `InvalidId`, `NotFound` or `Internal`.
    pub fn move_snippet(
        &self,
        id: String,
        group_id: String,
        to_index: u32,
    ) -> Result<(), SupercyError> {
        Ok(self
            .engine()?
            .move_snippet(parse_id(&id)?, parse_id(&group_id)?, position(to_index))?)
    }
}
