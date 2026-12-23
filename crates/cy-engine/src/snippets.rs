//! Snippets (FR-9.5): named groups of texts kept apart from the history, such as addresses or
//! signatures. The history's limits, expiry and clearing never touch them. The whole set is one
//! sealed meta record: it is small, and every change is written at once.

use std::borrow::Cow;

use cy_model::{DeviceTag, Hlc, ItemId, RepKind};
use cy_search::{IndexDoc, ListOrder, MatchMode, Query, SearchIndex};
use cy_store::Store;
use serde::{Deserialize, Serialize};

use crate::persist::new_id;
use crate::{Engine, EngineError};

/// Meta record holding the snippets.
pub(crate) const SNIPPETS_KEY: &str = "snippets";
/// Most groups.
pub(crate) const MAX_SNIPPET_GROUPS: usize = 50;
/// Most snippets in all groups together.
pub(crate) const MAX_SNIPPETS: usize = 1_000;
/// Longest group name or snippet title, in characters.
pub(crate) const MAX_SNIPPET_NAME_CHARS: usize = 60;
/// Longest snippet text, in characters.
pub(crate) const MAX_SNIPPET_CHARS: usize = 20_000;
/// Characters of a snippet's text that search looks at (its beginning).
const SEARCH_CHARS: usize = 512;

/// One snippet: an optional title and its text.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Snippet {
    /// Its id.
    pub id: ItemId,
    /// The group it is in.
    pub group: ItemId,
    /// A short name; empty when the text speaks for itself.
    pub title: String,
    /// The text pasted.
    pub text: String,
}

/// A group of snippets, as listed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SnippetGroup {
    /// Its id.
    pub id: ItemId,
    /// Its name.
    pub name: String,
    /// How many snippets it holds.
    pub count: usize,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct StoredGroup {
    id: ItemId,
    name: String,
    snippets: Vec<Snippet>,
}

/// Every group with its snippets, in order.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct SnippetBook {
    groups: Vec<StoredGroup>,
}

impl SnippetBook {
    /// The stored snippets (none when there are none yet), or `None` when the record is
    /// damaged: it cannot be decoded, or it holds what no change could have written (too many
    /// or too long entries). A damaged record never blocks the history; it is kept as it is
    /// and not overwritten until [`Engine::reset_snippets`].
    pub(crate) fn load(store: &Store) -> Result<Option<Self>, EngineError> {
        let Some(stored) = store.read_meta(SNIPPETS_KEY)? else {
            return Ok(Some(Self::default()));
        };
        Ok(ciborium::from_reader::<Self, _>(stored.expose())
            .ok()
            .filter(Self::is_valid))
    }

    /// Whether every limit a change enforces holds.
    fn is_valid(&self) -> bool {
        let names_ok = |group: &StoredGroup| {
            checked_name(&group.name, false).is_ok_and(|name| name == group.name)
        };
        let snippet_ok = |group: &StoredGroup, snippet: &Snippet| {
            snippet.group == group.id
                && checked_name(&snippet.title, true).is_ok_and(|title| title == snippet.title)
                && checked_text(&snippet.text).is_ok()
        };
        self.groups.len() <= MAX_SNIPPET_GROUPS
            && self.total() <= MAX_SNIPPETS
            && self.groups.iter().all(|group| {
                names_ok(group)
                    && group
                        .snippets
                        .iter()
                        .all(|snippet| snippet_ok(group, snippet))
            })
    }

    fn save(&self, store: &mut Store) -> Result<(), EngineError> {
        let mut bytes = Vec::new();
        ciborium::into_writer(self, &mut bytes).map_err(|_| EngineError::Internal)?;
        store.write_meta(SNIPPETS_KEY, &bytes)?;
        Ok(())
    }

    fn total(&self) -> usize {
        self.groups.iter().map(|g| g.snippets.len()).sum()
    }

    fn group_index(&self, id: ItemId) -> Result<usize, EngineError> {
        self.groups
            .iter()
            .position(|g| g.id == id)
            .ok_or(EngineError::NotFound)
    }

    fn snippet_position(&self, id: ItemId) -> Result<(usize, usize), EngineError> {
        self.groups
            .iter()
            .enumerate()
            .find_map(|(g, group)| {
                group
                    .snippets
                    .iter()
                    .position(|s| s.id == id)
                    .map(|s| (g, s))
            })
            .ok_or(EngineError::NotFound)
    }
}

/// A name or title without surrounding white space, within the length limit; `allow_empty`
/// for titles.
fn checked_name(name: &str, allow_empty: bool) -> Result<String, EngineError> {
    let name = name.trim();
    let length = name.chars().count();
    if (!allow_empty && length == 0)
        || length > MAX_SNIPPET_NAME_CHARS
        || name.contains(['\n', '\r'])
    {
        return Err(EngineError::InvalidSnippet);
    }
    Ok(name.to_owned())
}

fn checked_text(text: &str) -> Result<String, EngineError> {
    let length = text.chars().count();
    if text.trim().is_empty() || length > MAX_SNIPPET_CHARS {
        return Err(EngineError::InvalidSnippet);
    }
    Ok(text.to_owned())
}

impl Engine {
    /// The groups, in order.
    #[must_use]
    pub fn snippet_groups(&self) -> Vec<SnippetGroup> {
        self.snippets
            .groups
            .iter()
            .map(|g| SnippetGroup {
                id: g.id,
                name: g.name.clone(),
                count: g.snippets.len(),
            })
            .collect()
    }

    /// The snippets of a group, in order.
    ///
    /// # Errors
    ///
    /// [`EngineError::NotFound`] for an unknown group.
    pub fn snippets(&self, group: ItemId) -> Result<Vec<Snippet>, EngineError> {
        let index = self.snippets.group_index(group)?;
        Ok(self.snippets.groups[index].snippets.clone())
    }

    /// One snippet.
    ///
    /// # Errors
    ///
    /// [`EngineError::NotFound`].
    pub fn snippet(&self, id: ItemId) -> Result<Snippet, EngineError> {
        let (g, s) = self.snippets.snippet_position(id)?;
        Ok(self.snippets.groups[g].snippets[s].clone())
    }

    /// Snippets matching `query` (title or the beginning of the text; pinyin works as in the
    /// history), in group and snippet order, at most `limit`; within `group` when given.
    #[must_use]
    pub fn search_snippets(
        &self,
        query: &str,
        mode: MatchMode,
        group: Option<ItemId>,
        limit: usize,
    ) -> Vec<Snippet> {
        let query = Query::parse(query, mode);
        let candidates: Vec<&Snippet> = self
            .snippets
            .groups
            .iter()
            .filter(|g| group.is_none_or(|id| g.id == id))
            .flat_map(|g| g.snippets.iter())
            .collect();
        if query.is_empty() {
            return candidates.into_iter().take(limit).cloned().collect();
        }
        // The history's index, built for this search: the same matching (pinyin included) and
        // scores. Ties keep the snippets' order (earlier ones are stamped as more recent).
        let mut index = SearchIndex::new();
        let count = u64::try_from(candidates.len()).unwrap_or(u64::MAX);
        for (position, snippet) in candidates.iter().enumerate() {
            let start: String = snippet.text.chars().take(SEARCH_CHARS).collect();
            let rank = count - u64::try_from(position).unwrap_or(0);
            index.push(&IndexDoc {
                id: snippet.id,
                kind: RepKind::Text,
                pinned: false,
                pinned_at: None,
                last_used: Hlc::new(rank, 0, DeviceTag([0; 8])),
                first_copied_ms: rank,
                copy_count: 1,
                text: Cow::Owned(format!("{}\n{start}", snippet.title)),
            });
        }
        index
            .search(&query, None, ListOrder::default(), limit)
            .into_iter()
            .filter_map(|hit| {
                candidates
                    .iter()
                    .find(|s| s.id == hit.id)
                    .map(|s| (*s).clone())
            })
            .collect()
    }

    /// Adds a group at the end; returns its id.
    ///
    /// # Errors
    ///
    /// [`EngineError::InvalidSnippet`] for an empty or too long name, [`EngineError::SnippetLimit`]
    /// when there are already 50 groups, and storage failures.
    pub fn create_snippet_group(&mut self, name: &str) -> Result<ItemId, EngineError> {
        let name = checked_name(name, false)?;
        if self.snippets.groups.len() >= MAX_SNIPPET_GROUPS {
            return Err(EngineError::SnippetLimit);
        }
        let id = new_id()?;
        self.change_snippets(|book| {
            book.groups.push(StoredGroup {
                id,
                name,
                snippets: Vec::new(),
            });
            Ok(())
        })?;
        Ok(id)
    }

    /// Renames a group.
    ///
    /// # Errors
    ///
    /// [`EngineError::InvalidSnippet`], [`EngineError::NotFound`] and storage failures.
    pub fn rename_snippet_group(&mut self, id: ItemId, name: &str) -> Result<(), EngineError> {
        let name = checked_name(name, false)?;
        self.change_snippets(|book| {
            let index = book.group_index(id)?;
            book.groups[index].name = name;
            Ok(())
        })
    }

    /// Deletes a group with its snippets.
    ///
    /// # Errors
    ///
    /// [`EngineError::NotFound`] and storage failures.
    pub fn delete_snippet_group(&mut self, id: ItemId) -> Result<(), EngineError> {
        self.change_snippets(|book| {
            let index = book.group_index(id)?;
            book.groups.remove(index);
            Ok(())
        })
    }

    /// Moves a group to position `to` (clamped to the end).
    ///
    /// # Errors
    ///
    /// [`EngineError::NotFound`] and storage failures.
    pub fn move_snippet_group(&mut self, id: ItemId, to: usize) -> Result<(), EngineError> {
        self.change_snippets(|book| {
            let index = book.group_index(id)?;
            let group = book.groups.remove(index);
            let to = to.min(book.groups.len());
            book.groups.insert(to, group);
            Ok(())
        })
    }

    /// Adds a snippet at the end of `group`; returns its id.
    ///
    /// # Errors
    ///
    /// [`EngineError::InvalidSnippet`] for an empty or too long text or title,
    /// [`EngineError::SnippetLimit`] at 1,000 snippets, [`EngineError::NotFound`] for an
    /// unknown group, and storage failures.
    pub fn add_snippet(
        &mut self,
        group: ItemId,
        title: &str,
        text: &str,
    ) -> Result<ItemId, EngineError> {
        let title = checked_name(title, true)?;
        let text = checked_text(text)?;
        if self.snippets.total() >= MAX_SNIPPETS {
            return Err(EngineError::SnippetLimit);
        }
        let id = new_id()?;
        self.change_snippets(|book| {
            let index = book.group_index(group)?;
            book.groups[index].snippets.push(Snippet {
                id,
                group,
                title,
                text,
            });
            Ok(())
        })?;
        Ok(id)
    }

    /// Changes a snippet's title and text.
    ///
    /// # Errors
    ///
    /// [`EngineError::InvalidSnippet`], [`EngineError::NotFound`] and storage failures.
    pub fn update_snippet(
        &mut self,
        id: ItemId,
        title: &str,
        text: &str,
    ) -> Result<(), EngineError> {
        let title = checked_name(title, true)?;
        let text = checked_text(text)?;
        self.change_snippets(|book| {
            let (g, s) = book.snippet_position(id)?;
            let snippet = &mut book.groups[g].snippets[s];
            snippet.title = title;
            snippet.text = text;
            Ok(())
        })
    }

    /// Deletes a snippet.
    ///
    /// # Errors
    ///
    /// [`EngineError::NotFound`] and storage failures.
    pub fn delete_snippet(&mut self, id: ItemId) -> Result<(), EngineError> {
        self.change_snippets(|book| {
            let (g, s) = book.snippet_position(id)?;
            book.groups[g].snippets.remove(s);
            Ok(())
        })
    }

    /// Moves a snippet to position `to` of `group` (another group, or its own; clamped to the end).
    ///
    /// # Errors
    ///
    /// [`EngineError::NotFound`] for an unknown snippet or group, and storage failures.
    pub fn move_snippet(
        &mut self,
        id: ItemId,
        group: ItemId,
        to: usize,
    ) -> Result<(), EngineError> {
        self.change_snippets(|book| {
            let target = book.group_index(group)?;
            let (g, s) = book.snippet_position(id)?;
            let mut snippet = book.groups[g].snippets.remove(s);
            snippet.group = group;
            let list = &mut book.groups[target].snippets;
            list.insert(to.min(list.len()), snippet);
            Ok(())
        })
    }

    /// Whether the stored snippets record is damaged: it was left as it is, the snippets are
    /// empty, and changes are refused until [`Engine::reset_snippets`].
    #[must_use]
    pub fn snippets_damaged(&self) -> bool {
        self.snippets_damaged
    }

    /// Replaces a damaged snippets record with an empty one, on the user's request; changes
    /// are accepted again. Does nothing when the record is not damaged.
    ///
    /// # Errors
    ///
    /// Storage failures; the record stays damaged then.
    pub fn reset_snippets(&mut self) -> Result<(), EngineError> {
        if !self.snippets_damaged {
            return Ok(());
        }
        let empty = SnippetBook::default();
        empty.save(&mut self.store)?;
        self.snippets = empty;
        self.snippets_damaged = false;
        Ok(())
    }

    /// Applies `change` to a copy of the snippets and stores it; the snippets in memory change
    /// only when both succeed.
    fn change_snippets(
        &mut self,
        change: impl FnOnce(&mut SnippetBook) -> Result<(), EngineError>,
    ) -> Result<(), EngineError> {
        if self.snippets_damaged {
            return Err(EngineError::Store(cy_store::StoreError::Corrupt));
        }
        let mut next = self.snippets.clone();
        change(&mut next)?;
        next.save(&mut self.store)?;
        self.snippets = next;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use cy_platform::MemoryKeyStore;

    use super::*;

    fn engine(dir: &std::path::Path, keys: &MemoryKeyStore) -> Engine {
        Engine::open(dir, keys, 1_000).unwrap()
    }

    #[test]
    fn groups_and_snippets_are_kept_in_order_across_restarts() {
        let dir = tempfile::tempdir().unwrap();
        let keys = MemoryKeyStore::default();
        let (work, home) = {
            let mut engine = engine(dir.path(), &keys);
            let work = engine.create_snippet_group(" Work ").unwrap();
            let home = engine.create_snippet_group("Home").unwrap();
            engine
                .add_snippet(work, "Signature", "Best regards,\nThe Supercy team")
                .unwrap();
            engine.add_snippet(work, "", "demo@example.com").unwrap();
            engine.add_snippet(home, "地址", "示例路 1 号").unwrap();
            engine.move_snippet_group(home, 0).unwrap();
            (work, home)
        };
        let engine = engine(dir.path(), &keys);
        let groups = engine.snippet_groups();
        assert_eq!(
            groups
                .iter()
                .map(|g| (g.id, g.name.as_str(), g.count))
                .collect::<Vec<_>>(),
            vec![(home, "Home", 1), (work, "Work", 2)]
        );
        let titles: Vec<String> = engine
            .snippets(work)
            .unwrap()
            .into_iter()
            .map(|s| s.title)
            .collect();
        assert_eq!(titles, ["Signature", ""]);
    }

    #[test]
    fn snippets_are_edited_moved_and_deleted() {
        let dir = tempfile::tempdir().unwrap();
        let keys = MemoryKeyStore::default();
        let mut engine = engine(dir.path(), &keys);
        let a = engine.create_snippet_group("A").unwrap();
        let b = engine.create_snippet_group("B").unwrap();
        let first = engine.add_snippet(a, "one", "first").unwrap();
        let second = engine.add_snippet(a, "two", "second").unwrap();

        engine.update_snippet(first, "uno", "primero").unwrap();
        assert_eq!(engine.snippet(first).unwrap().text, "primero");
        engine.move_snippet(second, a, 0).unwrap();
        assert_eq!(engine.snippets(a).unwrap()[0].id, second);
        engine.move_snippet(first, b, 9).unwrap();
        assert_eq!(engine.snippet(first).unwrap().group, b);
        assert_eq!(engine.snippets(a).unwrap().len(), 1);

        engine.delete_snippet(second).unwrap();
        assert!(engine.snippets(a).unwrap().is_empty());
        engine.rename_snippet_group(b, "Bee").unwrap();
        engine.delete_snippet_group(b).unwrap();
        assert!(matches!(engine.snippet(first), Err(EngineError::NotFound)));
        assert_eq!(engine.snippet_groups().len(), 1);
    }

    #[test]
    fn names_and_texts_are_checked_and_limits_hold() {
        let dir = tempfile::tempdir().unwrap();
        let keys = MemoryKeyStore::default();
        let mut engine = engine(dir.path(), &keys);
        assert!(matches!(
            engine.create_snippet_group("  "),
            Err(EngineError::InvalidSnippet)
        ));
        assert!(matches!(
            engine.create_snippet_group(&"x".repeat(MAX_SNIPPET_NAME_CHARS + 1)),
            Err(EngineError::InvalidSnippet)
        ));
        assert!(matches!(
            engine.create_snippet_group("a\nb"),
            Err(EngineError::InvalidSnippet)
        ));
        let group = engine.create_snippet_group("G").unwrap();
        assert!(matches!(
            engine.add_snippet(group, "", " \n "),
            Err(EngineError::InvalidSnippet)
        ));
        assert!(matches!(
            engine.add_snippet(group, "", &"x".repeat(MAX_SNIPPET_CHARS + 1)),
            Err(EngineError::InvalidSnippet)
        ));
        assert!(matches!(
            engine.add_snippet(ItemId::random().unwrap(), "", "text"),
            Err(EngineError::NotFound)
        ));
        for n in 1..MAX_SNIPPET_GROUPS {
            engine.create_snippet_group(&format!("G{n}")).unwrap();
        }
        assert!(matches!(
            engine.create_snippet_group("one more"),
            Err(EngineError::SnippetLimit)
        ));
        for n in 0..MAX_SNIPPETS {
            engine.add_snippet(group, "", &format!("s{n}")).unwrap();
        }
        assert!(matches!(
            engine.add_snippet(group, "", "one more"),
            Err(EngineError::SnippetLimit)
        ));
    }

    #[test]
    fn search_finds_titles_texts_and_pinyin_within_a_group() {
        let dir = tempfile::tempdir().unwrap();
        let keys = MemoryKeyStore::default();
        let mut engine = engine(dir.path(), &keys);
        let work = engine.create_snippet_group("Work").unwrap();
        let home = engine.create_snippet_group("Home").unwrap();
        engine
            .add_snippet(work, "Signature", "Best regards")
            .unwrap();
        engine.add_snippet(home, "", "会议室在三楼").unwrap();

        let found = |query: &str, group| {
            engine
                .search_snippets(query, MatchMode::Fuzzy, group, 10)
                .into_iter()
                .map(|s| s.text)
                .collect::<Vec<_>>()
        };
        assert_eq!(found("sig", None), ["Best regards"]);
        assert_eq!(found("hys", None), ["会议室在三楼"]);
        assert!(found("hys", Some(work)).is_empty());
        assert_eq!(found("", None).len(), 2);
    }

    #[test]
    fn the_history_limits_and_clearing_leave_snippets_alone() {
        let dir = tempfile::tempdir().unwrap();
        let keys = MemoryKeyStore::default();
        let mut engine = engine(dir.path(), &keys);
        let group = engine.create_snippet_group("Kept").unwrap();
        engine.add_snippet(group, "", "kept").unwrap();
        engine.clear(false, 2_000).unwrap();
        assert_eq!(engine.snippets(group).unwrap().len(), 1);
    }

    #[test]
    fn a_damaged_record_opens_empty_and_is_never_overwritten() {
        let dir = tempfile::tempdir().unwrap();
        let keys = MemoryKeyStore::default();
        {
            let mut store = Store::open(dir.path(), &keys).unwrap();
            store.write_meta(SNIPPETS_KEY, b"not cbor").unwrap();
        }
        let mut engine = engine(dir.path(), &keys);
        assert!(engine.snippet_groups().is_empty());
        assert!(matches!(
            engine.create_snippet_group("New"),
            Err(EngineError::Store(cy_store::StoreError::Corrupt))
        ));
        drop(engine);
        let store = Store::open(dir.path(), &keys).unwrap();
        assert_eq!(
            store.read_meta(SNIPPETS_KEY).unwrap().unwrap().expose(),
            b"not cbor"
        );
    }

    #[test]
    fn a_record_over_the_limits_is_damaged_too_and_a_reset_clears_it() {
        let dir = tempfile::tempdir().unwrap();
        let keys = MemoryKeyStore::default();
        let id = ItemId::from_bytes([1; 16]);
        let book = SnippetBook {
            groups: vec![StoredGroup {
                id,
                name: "x".repeat(MAX_SNIPPET_NAME_CHARS + 1),
                snippets: Vec::new(),
            }],
        };
        {
            let mut store = Store::open(dir.path(), &keys).unwrap();
            book.save(&mut store).unwrap();
        }
        let mut engine = engine(dir.path(), &keys);
        assert!(engine.snippets_damaged());
        assert!(engine.snippet_groups().is_empty());

        engine.reset_snippets().unwrap();

        assert!(!engine.snippets_damaged());
        let group = engine.create_snippet_group("New").unwrap();
        drop(engine);
        let reopened = Engine::open(dir.path(), &keys, 2_000).unwrap();
        assert!(!reopened.snippets_damaged());
        assert_eq!(reopened.snippet_groups()[0].id, group);
    }
}
