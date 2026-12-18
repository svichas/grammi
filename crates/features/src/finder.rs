//! Fuzzy matcher (`nucleo`) over palette items. Matching runs on a worker thread.

use std::sync::Arc;

use nucleo::pattern::{CaseMatching, Normalization};
use nucleo::{Config, Matcher, Nucleo};

use crate::{Item, Match};

/// Fuzzy matcher (`nucleo`) over palette items, matching on a background thread.
pub struct Finder {
    nucleo: Nucleo<usize>,
    matcher: Matcher,
}

impl Finder {
    /// `notify` is called from a worker thread when new results are ready.
    pub fn new(notify: Arc<dyn Fn() + Send + Sync>) -> Self {
        Self {
            // One worker: a palette is thousands of short strings, not a codebase.
            nucleo: Nucleo::new(Config::DEFAULT, notify, Some(1), 1),
            matcher: Matcher::new(Config::DEFAULT),
        }
    }

    pub fn set_items(&mut self, items: Vec<Item>) {
        self.nucleo.restart(true);
        let injector = self.nucleo.injector();
        for (index, item) in items.into_iter().enumerate() {
            injector.push(index, move |_, columns| {
                columns[0] = item.text.into();
            });
        }
    }

    /// Start matching `pattern`. Results arrive through `notify`, and [`Finder::matches`]
    /// also picks up whatever is ready.
    pub fn set_pattern(&mut self, pattern: &str) {
        self.nucleo
            .pattern
            .reparse(0, pattern, CaseMatching::Smart, Normalization::Smart, false);
    }

    /// Best matches so far, best first. `item` indexes the list last given to
    /// [`Finder::set_items`].
    pub fn matches(&mut self, limit: usize) -> Vec<Match> {
        self.nucleo.tick(10);
        let count = self
            .nucleo
            .snapshot()
            .matched_item_count()
            .min(limit as u32);
        let pattern = self.nucleo.snapshot().pattern().column_pattern(0).clone();
        let rows: Vec<_> = (0..count)
            .filter_map(|rank| {
                let item = self.nucleo.snapshot().get_matched_item(rank)?;
                Some((*item.data, item.matcher_columns[0].clone()))
            })
            .collect();
        rows.into_iter()
            .map(|(item, text)| {
                let mut indices = Vec::new();
                let score = pattern
                    .indices(text.slice(..), &mut self.matcher, &mut indices)
                    .unwrap_or(0);
                indices.sort_unstable();
                indices.dedup();
                Match {
                    item,
                    score,
                    indices,
                }
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use std::thread;
    use std::time::Duration;

    use crate::ItemKind;

    use super::*;

    #[test]
    fn the_best_match_comes_first() {
        let mut finder = Finder::new(Arc::new(|| {}));
        finder.set_items(vec![
            Item {
                kind: ItemKind::Action,
                text: "new tab".into(),
            },
            Item {
                kind: ItemKind::Snippet,
                text: "git status".into(),
            },
        ]);
        finder.set_pattern("git");
        let mut found = Vec::new();
        for _ in 0..50 {
            found = finder.matches(10);
            if found.iter().any(|row| row.item == 1) {
                break;
            }
            thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(found.first().map(|row| row.item), Some(1));
        assert!(!found[0].indices.is_empty());
    }
}
