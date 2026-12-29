//! Bounded Undo/Redo snapshot history stack with click-to-jump rewind/fast-forward.

use super::SnapshotPayload;
use std::collections::VecDeque;

const MAX_HISTORY: usize = 100;

#[derive(Clone, Debug)]
pub(crate) struct HistoryEntry {
    pub(crate) label: String,
    pub(crate) snapshot: SnapshotPayload,
}

#[derive(Clone, Debug)]
pub(crate) struct HistoryStack {
    entries: VecDeque<HistoryEntry>,
    cursor: usize,
}

impl HistoryStack {
    pub(crate) fn new(initial_label: impl Into<String>, snapshot: SnapshotPayload) -> Self {
        let mut entries = VecDeque::new();
        entries.push_back(HistoryEntry {
            label: initial_label.into(),
            snapshot,
        });
        Self { entries, cursor: 0 }
    }

    pub(crate) fn push(&mut self, label: String, snapshot: SnapshotPayload) {
        // Drop any redo tail past current cursor.
        while self.entries.len() > self.cursor + 1 {
            self.entries.pop_back();
        }
        self.entries.push_back(HistoryEntry { label, snapshot });
        if self.entries.len() > MAX_HISTORY {
            self.entries.pop_front();
        } else {
            self.cursor += 1;
        }
        self.cursor = self.entries.len().saturating_sub(1);
    }

    pub(crate) fn can_undo(&self) -> bool {
        self.cursor > 0
    }

    pub(crate) fn can_redo(&self) -> bool {
        self.cursor + 1 < self.entries.len()
    }

    pub(crate) fn undo(&mut self) -> Option<(String, SnapshotPayload)> {
        if !self.can_undo() {
            return None;
        }
        self.cursor -= 1;
        let entry = self.entries.get(self.cursor)?;
        Some((entry.label.clone(), entry.snapshot.clone()))
    }

    pub(crate) fn redo(&mut self) -> Option<(String, SnapshotPayload)> {
        if !self.can_redo() {
            return None;
        }
        self.cursor += 1;
        let entry = self.entries.get(self.cursor)?;
        Some((entry.label.clone(), entry.snapshot.clone()))
    }

    pub(crate) fn jump_to(&mut self, idx: usize) -> Option<(String, SnapshotPayload)> {
        if idx >= self.entries.len() {
            return None;
        }
        self.cursor = idx;
        let entry = self.entries.get(idx)?;
        Some((entry.label.clone(), entry.snapshot.clone()))
    }

    pub(crate) fn entries(&self) -> &VecDeque<HistoryEntry> {
        &self.entries
    }

    pub(crate) fn cursor(&self) -> usize {
        self.cursor
    }
}
