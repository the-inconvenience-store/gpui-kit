use std::{fmt::Debug, ops::Range};

use crate::{history::HistoryItem, input::Selection};

#[derive(Debug, PartialEq, Clone)]
pub struct Change {
    pub(crate) old_range: Selection,
    pub(crate) old_text: String,
    pub(crate) new_range: Selection,
    pub(crate) new_text: String,
    version: usize,
}

impl Change {
    pub fn new(
        old_range: impl Into<Selection>,
        old_text: &str,
        new_range: impl Into<Selection>,
        new_text: &str,
    ) -> Self {
        Self {
            old_range: old_range.into(),
            old_text: old_text.to_string(),
            new_range: new_range.into(),
            new_text: new_text.to_string(),
            version: 0,
        }
    }
}

/// Project an external removal through each historical text state, starting
/// with the most recent entry on this undo or redo stack.
pub(super) fn rebase_removal(
    stack: &mut Vec<Change>,
    mut removed: Range<usize>,
    undo: bool,
    (keep_left, keep_right): (bool, bool),
) {
    let mut coordinates_known = true;
    stack.reverse();
    stack.retain_mut(|change| {
        if !coordinates_known {
            return false;
        }
        let (current, other) = if undo {
            (&change.new_range, &change.old_range)
        } else {
            (&change.old_range, &change.new_range)
        };
        let current_len = current.end - current.start;
        let other_len = other.end - other.start;
        if current.end < removed.start
            || (current.end == removed.start && (current_len != 0 || keep_left))
        {
            removed.start = removed.start - current_len + other_len;
            removed.end = removed.end - current_len + other_len;
            return true;
        }
        if current.start > removed.end
            || (current.start == removed.end && (current_len != 0 || keep_right))
        {
            let len = removed.len();
            change.old_range = (change.old_range.start - len..change.old_range.end - len).into();
            change.new_range = (change.new_range.start - len..change.new_range.end - len).into();
            return true;
        }
        if current.start >= removed.start && current.end <= removed.end {
            removed.end = removed.end - current_len + other_len;
            return false;
        }
        let (now, then) = if undo {
            (&change.new_text, &change.old_text)
        } else {
            (&change.old_text, &change.new_text)
        };
        if current.start < removed.start && current.end <= removed.end {
            let tail = current.end - removed.start;
            if now
                .get(now.len() - tail..)
                .is_some_and(|suffix| then.ends_with(suffix))
            {
                removed.start = removed.start - current_len + other_len;
                removed.end = removed.end - current_len + other_len;
                change.old_text.truncate(change.old_text.len() - tail);
                change.new_text.truncate(change.new_text.len() - tail);
                let start = change.old_range.start;
                change.old_range = (start..start + change.old_text.len()).into();
                change.new_range = (start..start + change.new_text.len()).into();
                return change.old_text != change.new_text;
            }
        }
        if current.start >= removed.start && current.end > removed.end {
            let head = removed.end - current.start;
            if now
                .get(..head)
                .is_some_and(|prefix| then.starts_with(prefix))
            {
                change.old_text.drain(..head);
                change.new_text.drain(..head);
                let start = removed.start;
                change.old_range = (start..start + change.old_text.len()).into();
                change.new_range = (start..start + change.new_text.len()).into();
                return change.old_text != change.new_text;
            }
        }
        // Without matching boundary text older offsets cannot be projected.
        coordinates_known = false;
        false
    });
    stack.reverse();
}

/// Rebase a stack through disjoint source slices moved to different offsets.
/// Keep a whole Undo group or none of it; rejected edits still advance the
/// original coordinates so independent, older history can remain usable.
pub(super) fn rebase_layout(stack: &mut Vec<Change>, pieces: &[(Range<usize>, usize)], undo: bool) {
    if stack.is_empty() {
        return;
    }
    let mut pieces = pieces.to_vec();
    let mut trial = Vec::new();
    let mut mapped = Vec::new();
    let mut rejected = Vec::new();
    for group in stack.chunk_by_mut(|a, b| a.version == b.version).rev() {
        trial.clone_from(&pieces);
        mapped.clear();
        for change in group.iter().rev() {
            let (current, prior_len) = change.projection(undo);
            let Some(start) = project_layout_edit(&mut trial, current, prior_len) else {
                break;
            };
            mapped.push(start);
        }
        if mapped.len() == group.len() {
            std::mem::swap(&mut pieces, &mut trial);
            for (change, &start) in group.iter_mut().rev().zip(&mapped) {
                change.old_range = (start..start + change.old_text.len()).into();
                change.new_range = (start..start + change.new_text.len()).into();
            }
        } else {
            rejected.push(group[0].version);
            for change in group.iter().rev() {
                let (current, prior_len) = change.projection(undo);
                skip_layout_edit(&mut pieces, &mut trial, current, prior_len);
            }
        }
    }
    if !rejected.is_empty() {
        rejected.sort_unstable();
        stack.retain(|change| rejected.binary_search(&change.version).is_err());
    }
}

impl Change {
    fn projection(&self, undo: bool) -> (Range<usize>, usize) {
        let (current, prior) = if undo {
            (&self.new_range, &self.old_range)
        } else {
            (&self.old_range, &self.new_range)
        };
        (current.start..current.end, prior.end - prior.start)
    }
}

fn project_layout_edit(
    pieces: &mut [(Range<usize>, usize)],
    current: Range<usize>,
    prior_len: usize,
) -> Option<usize> {
    let index = pieces
        .iter()
        .position(|(source, _)| current.start >= source.start && current.end <= source.end)?;
    let (source, destination) = &pieces[index];
    let destination = *destination;
    let start = destination + (current.start - source.start);
    let resize = |offset: usize| offset - current.len() + prior_len;
    for (index_of_piece, (source, target)) in pieces.iter_mut().enumerate() {
        if index_of_piece > index {
            source.start = resize(source.start);
        }
        if index_of_piece >= index {
            source.end = resize(source.end);
        }
        if *target > destination {
            *target = resize(*target);
        }
    }
    Some(start)
}

fn skip_layout_edit(
    pieces: &mut Vec<(Range<usize>, usize)>,
    spare: &mut Vec<(Range<usize>, usize)>,
    current: Range<usize>,
    prior_len: usize,
) {
    spare.clear();
    let resize = |offset: usize| offset - current.len() + prior_len;
    for (source, target) in &*pieces {
        let target = *target;
        if source.end <= current.start {
            spare.push((source.clone(), target));
        } else if source.start >= current.end {
            spare.push((resize(source.start)..resize(source.end), target));
        } else {
            // This edit remains in the published buffer. The original stack
            // continues past it; only the untouched ends can still be mapped.
            if source.start < current.start {
                spare.push((source.start..current.start, target));
            }
            if source.end > current.end {
                spare.push((
                    resize(current.end)..resize(source.end),
                    target + (current.end - source.start),
                ));
            }
        }
    }
    std::mem::swap(pieces, spare);
}

impl HistoryItem for Change {
    fn version(&self) -> usize {
        self.version
    }

    fn set_version(&mut self, version: usize) {
        self.version = version;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relocated_undo_and_redo_follow_each_text_slice() {
        let pieces = [(0..4, 0), (4..8, 18), (12..18, 8)];
        let mut undo = vec![
            Change::new(4..8, "tail", 4..8, "TAIL"),
            Change::new(16..16, "", 16..18, "++"),
        ];
        rebase_layout(&mut undo, &pieces, true);
        let mut edited = "head\n\u{2063}same++\n\u{2063}TAIL".to_owned();
        for change in undo.iter().rev() {
            let range = change.new_range.start..change.new_range.end;
            assert_eq!(&edited[range.clone()], change.new_text);
            edited.replace_range(range, &change.old_text);
        }
        assert_eq!(edited, "head\n\u{2063}same\n\u{2063}tail");

        let mut redo = vec![
            Change::new(16..16, "", 16..18, "++"),
            Change::new(4..8, "tail", 4..8, "TAIL"),
        ];
        rebase_layout(&mut redo, &[(0..4, 0), (4..8, 16), (12..16, 8)], false);
        for change in redo.iter().rev() {
            let range = change.old_range.start..change.old_range.end;
            assert_eq!(&edited[range.clone()], change.old_text);
            edited.replace_range(range, &change.new_text);
        }
        assert_eq!(edited, "head\n\u{2063}same++\n\u{2063}TAIL");
    }

    #[test]
    fn a_group_crossing_a_new_boundary_is_dropped_atomically() {
        let older = Change::new(0..0, "", 0..1, "X");
        let mut crossing = Change::new(3..5, "ab", 3..6, "A!B");
        crossing.set_version(1);
        let mut same_group = Change::new(6..7, "c", 6..7, "C");
        same_group.set_version(1);
        let mut later = Change::new(7..8, "d", 7..8, "D");
        later.set_version(2);
        let mut undo = vec![older, crossing, same_group, later];
        rebase_layout(&mut undo, &[(0..4, 0), (4..9, 8)], true);
        assert_eq!(undo.len(), 2);
        assert_eq!(undo[0].new_range.start, 0);
        assert_eq!(undo[1].new_range.start, 11);
        assert_eq!(undo[1].old_text, "d");
    }
}
