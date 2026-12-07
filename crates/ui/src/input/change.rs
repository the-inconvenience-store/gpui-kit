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

impl HistoryItem for Change {
    fn version(&self) -> usize {
        self.version
    }

    fn set_version(&mut self, version: usize) {
        self.version = version;
    }
}
