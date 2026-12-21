//! The selected regions and how clicks and boxes change them (task G2).
//! Pure logic: the caller does the hit testing.

use std::collections::BTreeSet;

/// How a click or a box combines with the current selection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Combine {
    /// Replace the selection.
    Replace,
    /// Add (Shift).
    Add,
    /// Remove (Ctrl).
    Remove,
}

#[derive(Debug, Default, Clone)]
pub struct Selection {
    ids: BTreeSet<u32>,
}

impl Selection {
    pub fn ids(&self) -> &BTreeSet<u32> {
        &self.ids
    }

    pub fn len(&self) -> usize {
        self.ids.len()
    }

    pub fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }

    pub fn contains(&self, id: u32) -> bool {
        self.ids.contains(&id)
    }

    pub fn clear(&mut self) {
        self.ids.clear();
    }

    /// The only selected region, if exactly one is selected.
    pub fn single(&self) -> Option<u32> {
        (self.ids.len() == 1).then(|| *self.ids.first().unwrap())
    }

    /// A click. `chain` is the region under the cursor followed by its
    /// ancestors (empty on paper or ink). `again` is true when the click
    /// lands where the previous one did: then a single selected region on
    /// the chain gives way to its parent, and the outermost to the
    /// innermost again, so repeated clicks walk out from a chair to its room.
    pub fn click(&mut self, chain: &[u32], combine: Combine, again: bool) {
        let Some(&hit) = chain.first() else {
            if combine == Combine::Replace {
                self.ids.clear();
            }
            return;
        };
        match combine {
            Combine::Add => {
                // Shift-click toggles, as in most editors.
                if !self.ids.remove(&hit) {
                    self.ids.insert(hit);
                }
            }
            Combine::Remove => {
                self.ids.remove(&hit);
            }
            Combine::Replace => {
                let next = match (again, self.single()) {
                    (true, Some(s)) => match chain.iter().position(|&a| a == s) {
                        Some(i) => chain[(i + 1) % chain.len()],
                        None => hit,
                    },
                    _ => hit,
                };
                self.ids.clear();
                self.ids.insert(next);
            }
        }
    }

    /// A box or a list action selecting `ids`.
    pub fn apply(&mut self, ids: impl IntoIterator<Item = u32>, combine: Combine) {
        match combine {
            Combine::Replace => {
                self.ids.clear();
                self.ids.extend(ids);
            }
            Combine::Add => self.ids.extend(ids),
            Combine::Remove => {
                for id in ids {
                    self.ids.remove(&id);
                }
            }
        }
    }

    /// Drops ids that are not regions of the current analysis.
    pub fn retain(&mut self, keep: impl Fn(u32) -> bool) {
        self.ids.retain(|&id| keep(id));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(s: &Selection) -> Vec<u32> {
        s.ids().iter().copied().collect()
    }

    #[test]
    fn repeated_clicks_walk_out_and_wrap() {
        let mut s = Selection::default();
        let chain = [7, 3, 1]; // chair in a room in a floor
        s.click(&chain, Combine::Replace, false);
        assert_eq!(ids(&s), [7]);
        s.click(&chain, Combine::Replace, true);
        assert_eq!(ids(&s), [3]);
        s.click(&chain, Combine::Replace, true);
        assert_eq!(ids(&s), [1]);
        s.click(&chain, Combine::Replace, true);
        assert_eq!(ids(&s), [7], "wraps to the innermost");
        // A click elsewhere starts again at the innermost.
        s.click(&[9, 3, 1], Combine::Replace, false);
        assert_eq!(ids(&s), [9]);
    }

    #[test]
    fn shift_toggles_ctrl_removes_paper_clears() {
        let mut s = Selection::default();
        s.click(&[4], Combine::Replace, false);
        s.click(&[5, 2], Combine::Add, false);
        assert_eq!(ids(&s), [4, 5]);
        s.click(&[4], Combine::Add, false);
        assert_eq!(ids(&s), [5]);
        s.click(&[5], Combine::Remove, false);
        assert!(s.is_empty());
        s.apply([1, 2, 3], Combine::Replace);
        s.click(&[], Combine::Add, false);
        assert_eq!(s.len(), 3, "shift-click on paper keeps the selection");
        s.click(&[], Combine::Replace, false);
        assert!(s.is_empty());
    }

    #[test]
    fn boxes_add_and_remove() {
        let mut s = Selection::default();
        s.apply([1, 2], Combine::Replace);
        s.apply([2, 3], Combine::Add);
        assert_eq!(ids(&s), [1, 2, 3]);
        s.apply([1, 3], Combine::Remove);
        assert_eq!(ids(&s), [2]);
        s.retain(|id| id != 2);
        assert!(s.single().is_none());
    }
}
