#![allow(clippy::unwrap_used, reason = "tests")]

use cy_model::DeviceTag;
use proptest::prelude::*;

use super::*;
use crate::reference;

/// Characters for random texts and queries: ASCII in both cases, accented letters, characters
/// whose lowercase form is special and Chinese, some with several readings.
const POOL: &[char] = &[
    'a', 'e', 'h', 'i', 'k', 'n', 'o', 's', 'y', 'A', 'H', 'I', 'K', 'Y', '1', ' ', ' ', '-', '.',
    'é', 'É', '\u{130}', '\u{212A}', 'Σ', '会', '议', '银', '行', '长', '乐',
];

fn text(max: usize) -> impl Strategy<Value = String> {
    prop::collection::vec(prop::sample::select(POOL), 0..max)
        .prop_map(|chars| chars.into_iter().collect::<String>())
}

/// Search as it was before scoring was rewritten: the old mask, the old scorer, every hit
/// sorted.
fn reference_search(
    index: &SearchIndex,
    query: &Query,
    kind: Option<RepKind>,
    order: ListOrder,
    limit: usize,
) -> Vec<Hit> {
    if query.is_empty() {
        return index.search(query, kind, order, limit);
    }
    let scored = |subsequence: bool| {
        index
            .entries
            .iter()
            .filter(|e| kind_matches(kind, e.kind))
            .filter(|e| {
                let hays: Vec<&str> = e.haystacks(true).collect();
                let mask = reference::char_mask(hays.iter().flat_map(|h| h.chars()));
                query.terms().iter().all(|t| {
                    let m = reference::char_mask(t.iter().copied());
                    mask & m == m
                })
            })
            .filter_map(|e| {
                query
                    .terms()
                    .iter()
                    .try_fold(0u32, |total, term| {
                        let best = e
                            .haystacks(subsequence)
                            .filter_map(|hay| reference::score(hay, term, subsequence))
                            .max()?;
                        Some(total.saturating_add(best))
                    })
                    .map(|s| (s, e))
            })
            .collect::<Vec<_>>()
    };
    let mut hits = match query.mode() {
        MatchMode::Fuzzy => scored(true),
        MatchMode::Exact => scored(false),
        MatchMode::Regex => index.regex_hits(query, kind),
        MatchMode::Mixed => {
            let exact = scored(false);
            if exact.is_empty() {
                let regex = index.regex_hits(query, kind);
                if regex.is_empty() {
                    scored(true)
                } else {
                    regex
                }
            } else {
                exact
            }
        }
    };
    hits.sort_unstable_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.compare(b.1, order)));
    hits.into_iter()
        .take(limit)
        .map(|(score, e)| Hit { id: e.id, score })
        .collect()
}

#[derive(Clone, Debug)]
struct Doc {
    text: String,
    image: bool,
    pinned: bool,
    pinned_at: u8,
    first_copied_ms: u8,
    copy_count: u8,
}

fn doc() -> impl Strategy<Value = Doc> {
    (
        text(40),
        any::<bool>(),
        any::<bool>(),
        any::<(u8, u8, u8)>(),
    )
        .prop_map(
            |(text, image, pinned, (pinned_at, first_copied_ms, copy_count))| Doc {
                text,
                image,
                pinned,
                pinned_at: pinned_at % 4,
                first_copied_ms: first_copied_ms % 4,
                copy_count: copy_count % 4,
            },
        )
}

/// An index of `docs`; every item has its own last use, as real items do.
fn build(docs: &[Doc]) -> SearchIndex {
    let mut index = SearchIndex::new();
    for (n, doc) in (0u64..).zip(docs) {
        let mut id = [0u8; 16];
        id[..8].copy_from_slice(&n.to_be_bytes());
        index.push(&IndexDoc {
            id: ItemId::from_bytes(id),
            kind: if doc.image {
                RepKind::Image
            } else {
                RepKind::Text
            },
            pinned: doc.pinned,
            pinned_at: doc
                .pinned
                .then(|| Hlc::new(u64::from(doc.pinned_at), 0, DeviceTag::default())),
            last_used: Hlc::new(n, 0, DeviceTag::default()),
            first_copied_ms: u64::from(doc.first_copied_ms),
            copy_count: u32::from(doc.copy_count),
            text: Cow::Borrowed(&doc.text),
        });
    }
    index
}

fn mode() -> impl Strategy<Value = MatchMode> {
    prop::sample::select(vec![
        MatchMode::Fuzzy,
        MatchMode::Exact,
        MatchMode::Mixed,
        MatchMode::Regex,
    ])
}

fn order() -> impl Strategy<Value = ListOrder> {
    (
        prop::sample::select(vec![
            SortOrder::LastUsed,
            SortOrder::FirstCopied,
            SortOrder::CopyCount,
        ]),
        any::<bool>(),
    )
        .prop_map(|(sort, top)| ListOrder {
            sort,
            pins: if top {
                PinPosition::Top
            } else {
                PinPosition::Bottom
            },
        })
}

/// A query: random characters, or characters picked in order from one of the texts.
fn query_text(
    docs: &[Doc],
    random: &str,
    from: prop::sample::Index,
    picks: &[prop::sample::Index],
) -> String {
    let source: Vec<char> = docs
        .get(from.index(docs.len().max(1)))
        .map(|d| d.text.chars().collect())
        .unwrap_or_default();
    if source.is_empty() || picks.is_empty() {
        return random.to_owned();
    }
    let mut indices: Vec<usize> = picks.iter().map(|i| i.index(source.len())).collect();
    indices.sort_unstable();
    indices.dedup();
    indices.iter().map(|&i| source[i]).collect()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    #[test]
    fn search_matches_the_reference(
        docs in prop::collection::vec(doc(), 0..30),
        random in text(10),
        from in any::<prop::sample::Index>(),
        picks in prop::collection::vec(any::<prop::sample::Index>(), 0..8),
        mode in mode(),
        order in order(),
        kind in prop::sample::select(vec![None, Some(RepKind::Text), Some(RepKind::Image)]),
        limit in 0usize..12,
    ) {
        let index = build(&docs);
        let query = Query::parse(&query_text(&docs, &random, from, &picks), mode);

        prop_assert_eq!(
            index.search(&query, kind, order, limit),
            reference_search(&index, &query, kind, order, limit)
        );
    }
}
