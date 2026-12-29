// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Marker and CompletedMarker for node lifecycle management.

use vlie_common::SyntaxKind;

use super::core::Parser;
use super::event::Event;

/// A marker for an incomplete node. Must be completed or abandoned.
/// Emits a Placeholder event on creation; `complete()` overwrites it with Start.
#[must_use = "Markers must be completed or abandoned"]
pub(crate) struct Marker {
    /// Index into events vec where this marker's Placeholder lives.
    pos: u32,
    /// Set to true when complete() or abandon() is called.
    completed: bool,
    /// If this marker was created by `CompletedMarker::precede()`, the event
    /// index of the original Start event that had its `forward_parent` set to
    /// point here. On abandon, we must reset that `forward_parent` to `None`
    /// so the chain does not dangle into a Placeholder.
    preceding_pos: Option<u32>,
}

impl Marker {
    /// Create a new marker at the given event position.
    pub(super) fn new(pos: u32) -> Self {
        Marker {
            pos,
            completed: false,
            preceding_pos: None,
        }
    }

    /// Create a marker that was opened via `CompletedMarker::precede()`.
    pub(super) fn new_preceding(pos: u32, preceding_pos: u32) -> Self {
        Marker {
            pos,
            completed: false,
            preceding_pos: Some(preceding_pos),
        }
    }

    /// Complete this node with the given kind. Returns a CompletedMarker.
    pub fn complete(mut self, p: &mut Parser<'_>, kind: SyntaxKind) -> CompletedMarker {
        self.completed = true;
        let idx = self.pos as usize;
        match &mut p.events[idx] {
            slot @ Event::Placeholder => {
                *slot = Event::Start {
                    kind,
                    forward_parent: None,
                };
            }
            _ => unreachable!("Marker::complete called on non-Placeholder event"),
        }
        p.events.push(Event::Finish);
        CompletedMarker {
            pos: self.pos,
            kind,
        }
    }

    /// Complete this node, or make none when the parser has taken no token
    /// since `start`: recovery then found nothing to put in it, and an empty
    /// node gives later stages an empty place to report at.
    pub fn complete_unless_empty(self, p: &mut Parser<'_>, start: usize, kind: SyntaxKind) {
        if p.current_pos() == start {
            self.abandon(p);
        } else {
            self.complete(p, kind);
        }
    }

    /// Abandon this marker — the Placeholder remains but is treated as no-op by TreeSink.
    pub fn abandon(mut self, p: &mut Parser<'_>) {
        self.completed = true;
        // If this marker was created via precede(), the original Start event had its
        // forward_parent set to point here. Since this Placeholder is never converted
        // to a Start, the chain would dangle. Reset the original forward_parent to None.
        if let Some(orig_pos) = self.preceding_pos
            && let super::event::Event::Start { forward_parent, .. } =
                &mut p.events[orig_pos as usize]
        {
            *forward_parent = None;
        }
        // The Placeholder event remains in the event list; TreeSink skips it.
    }
}

impl Drop for Marker {
    fn drop(&mut self) {
        if !self.completed && cfg!(debug_assertions) && !std::thread::panicking() {
            panic!("Marker dropped without being completed or abandoned");
        }
    }
}

/// A completed node. Can be used to wrap this node in a parent (precede).
#[derive(Debug, Clone, Copy)]
pub(crate) struct CompletedMarker {
    pos: u32,
    kind: SyntaxKind,
}

impl CompletedMarker {
    /// Wrap this completed node in a new parent node.
    /// Used for left-recursive structures in Pratt parsing.
    pub fn precede(self, p: &mut Parser<'_>) -> Marker {
        let new_pos = p.events.len() as u32;
        p.events.push(Event::Placeholder);
        // Set forward_parent on the original Start to point to the new event.
        let delta = new_pos - self.pos;
        match &mut p.events[self.pos as usize] {
            Event::Start { forward_parent, .. } => {
                *forward_parent = Some(delta);
            }
            _ => unreachable!("CompletedMarker::precede on non-Start event"),
        }
        // Track the original position so abandon() can reset forward_parent if needed.
        Marker::new_preceding(new_pos, self.pos)
    }

    /// The SyntaxKind this marker was completed with.
    #[inline]
    pub fn kind(&self) -> SyntaxKind {
        self.kind
    }

    /// Retarget the node kind in-place. The event stream hasn't been consumed yet,
    /// so rewriting the `Start` event is safe. Used to fix up a misclassified node
    /// when lookahead reveals different context (e.g. `Name` → `CLASS_TYPE` in `Name[]::new`).
    pub fn change_kind(mut self, p: &mut Parser<'_>, new_kind: SyntaxKind) -> CompletedMarker {
        match &mut p.events[self.pos as usize] {
            super::event::Event::Start { kind, .. } => {
                *kind = new_kind;
            }
            _ => unreachable!("CompletedMarker::change_kind on non-Start event"),
        }
        self.kind = new_kind;
        self
    }
}
