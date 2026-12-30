// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Language-agnostic greedy Wadler-Lindig document printer.
//!
//! The printer consumes only the document IR and layout options.
//! It renders a [`FormatElement`] IR tree into formatted UTF-8 text plus a
//! `(source_offset, output_offset)` source map, deciding only:
//!
//! - whether each [`FormatElement::Group`] prints flat or breaks when its flat
//!   width exceeds the remaining line width (`REQ-8207`);
//! - indentation levels for [`FormatElement::Indent`] using spaces or tabs;
//! - flattest-first variant selection for [`FormatElement::BestFitting`]
//!   (`REQ-8217`);
//! - [`FormatElement::LineSuffix`] buffering and flushing before the next real
//!   line break or end of file;
//! - byte-for-byte emission of [`FormatElement::Verbatim`] regions; and
//! - a space between two source texts that would read as another token when
//!   the layout puts nothing between them.
//!
//! Printing is linear in the document. Each element is written once, a group
//! is measured up to the line width, and the search for a hard break is
//! remembered per element. Only a [`FormatElement::BestFitting`] whose first
//! layout doesn't fit is measured again inside, at most once per level of
//! nesting, which the frontends bound.

use rustc_hash::FxHashMap;
use text_size::{TextRange, TextSize};

use crate::ir::{FormatElement, LineMode};
use crate::{FormatOptions, IndentStyle, Printed, SourceMapEntry};

/// Printing mode for the current command on the printer stack.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
enum PrintMode {
    /// Print soft breaks inline (empty or single space).
    Flat,
    /// Print soft breaks as newlines with indentation.
    Expanded,
}

/// One element to render at a fixed indentation depth and mode.
#[derive(Copy, Clone, Debug)]
struct Command<'a> {
    indent: u32,
    mode: PrintMode,
    /// Whether the enclosing layout was chosen after measuring all of it, so
    /// each choice inside it already fits with its first variant.
    settled: bool,
    element: &'a FormatElement,
}

/// The end of the text printed last, to tell whether the next text would join
/// it into another token.
#[derive(Copy, Clone, Debug, Default)]
struct Seam<'a> {
    last: Option<(TextSize, &'a str)>,
}

impl<'a> Seam<'a> {
    /// Records `text` from `range`, and returns whether it needs a space in
    /// front when nothing else separates it from the text before.
    ///
    /// The parts of a string template and of a label touch in the source and
    /// were read as separate tokens. No source has two touching signs, but a
    /// spliced tree can.
    fn joins(&mut self, text: &'a str, range: TextRange) -> bool {
        self.last
            .replace((range.end(), text))
            .is_some_and(|(end, last)| {
                (end < range.start() || last.ends_with(['+', '-', '!'])) && joins(last, text)
            })
    }

    /// Something separates the text before from the text after.
    fn part(&mut self) {
        self.last = None;
    }
}

/// The operators of Java and Kotlin with more than one character. Longer ones
/// that start with one of these need no entry. `>>` has none: two `>` close
/// nested type arguments.
const OPERATORS: [&str; 32] = [
    "++", "--", "+=", "-=", "*=", "/=", "%=", "&=", "|=", "^=", "==", "!=", "<=", ">=", "<<", "&&",
    "||", "!!", "->", "=>", "::", "..", "...", "..<", "?.", "?:", ";;", "//", "/*", "\"\"", "\'\'",
    "``",
];

/// Whether `left` and `right` can read as one token where they meet: two words,
/// a word and the `@` of a label, a number and its fraction, an operator or a
/// quote split between them, or anything after a backslash.
pub(crate) fn joins(left: &str, right: &str) -> bool {
    let (Some(last), Some(next)) = (left.chars().next_back(), right.chars().next()) else {
        return false;
    };
    let word = |c: char| c.is_alphanumeric() || matches!(c, '_' | '$');
    let digit = |c: char| c.is_ascii_digit();
    last == '\\'
        || (word(last) && (word(next) || next == '@'))
        || (last == '$' && next == '"')
        || (digit(last)
            && right
                .strip_prefix('.')
                .is_some_and(|rest| rest.starts_with(digit)))
        || (digit(next) && left.ends_with('.') && !left.ends_with(".."))
        || OPERATORS.iter().any(|operator| {
            (1..operator.len()).any(|at| {
                let (start, end) = operator.split_at(at);
                left.ends_with(start) && right.starts_with(end)
            })
        })
}

/// An item on the explicit printer work stack.
#[derive(Copy, Clone, Debug)]
enum StackItem<'a> {
    Element(Command<'a>),
    Newline { newlines: u8, indent: u32 },
}

/// Prints a [`FormatElement`] tree using `options`, returning the formatted
/// code and its token source map.
pub fn print(root: &FormatElement, options: &FormatOptions) -> Printed {
    let mut printer = Printer::new(options);
    printer.run(root);
    // A final verbatim slice can already contain the file's line ending.
    if printer.pending_newlines > 0 && !printer.output.is_empty() && !printer.output.ends_with('\n')
    {
        printer.output.push('\n');
    }
    printer.finish()
}

/// Render through the last text element without adding a file terminator.
pub(crate) fn print_fragment(root: &FormatElement, options: &FormatOptions) -> Printed {
    let mut printer = Printer::new(options);
    printer.run(root);
    printer.finish()
}

struct Printer<'a> {
    options: &'a FormatOptions,
    output: String,
    source_map: Vec<[SourceMapEntry; 2]>,
    column: usize,
    pending_newlines: u8,
    pending_indent: u32,
    pending_space: bool,
    /// Whether the next text follows without a space or line break.
    no_break: bool,
    seam: Seam<'a>,
    line_suffixes: Vec<Command<'a>>,
    measure_buf: Vec<(bool, Command<'a>)>,
    /// Whether an element breaks a line whatever the width, by its address in
    /// the document.
    breaks: FxHashMap<*const FormatElement, bool>,
}

impl<'a> Printer<'a> {
    fn new(options: &'a FormatOptions) -> Self {
        Self {
            options,
            output: String::new(),
            source_map: Vec::new(),
            column: 0,
            pending_newlines: 0,
            pending_indent: 0,
            pending_space: false,
            no_break: false,
            seam: Seam::default(),
            line_suffixes: Vec::new(),
            measure_buf: Vec::new(),
            breaks: FxHashMap::default(),
        }
    }

    fn indent_width(&self) -> usize {
        usize::from(self.options.indent_width.max(1))
    }

    fn line_width(&self) -> usize {
        usize::from(self.options.line_width)
    }

    fn run(&mut self, root: &'a FormatElement) {
        let mut stack = Vec::with_capacity(64);
        stack.push(StackItem::Element(Command {
            indent: 0,
            mode: PrintMode::Expanded,
            settled: false,
            element: root,
        }));

        loop {
            while let Some(item) = stack.pop() {
                match item {
                    StackItem::Newline { newlines, indent } => {
                        self.pending_space = false;
                        self.pending_newlines = self.pending_newlines.max(newlines);
                        self.pending_indent = indent;
                    }
                    StackItem::Element(cmd) => self.step(cmd, &mut stack),
                }
            }

            if self.line_suffixes.is_empty() {
                break;
            }
            Self::drain_line_suffixes(&mut self.line_suffixes, &mut stack);
        }
    }

    fn step(&mut self, cmd: Command<'a>, stack: &mut Vec<StackItem<'a>>) {
        match cmd.element {
            FormatElement::StaticText(text) => {
                if !text.is_empty() {
                    self.flush_pending();
                    self.seam.part();
                    self.write_raw(text);
                }
            }
            FormatElement::SourceText { text, range } | FormatElement::Verbatim { text, range } => {
                if !text.is_empty() {
                    if self.pending_newlines > 0 || self.pending_space {
                        self.seam.part();
                    }
                    if self.seam.joins(text, *range) {
                        self.pending_space = true;
                    }
                    self.flush_pending();
                    let start_out =
                        TextSize::try_from(self.output.len()).unwrap_or(TextSize::from(u32::MAX));
                    self.write_raw(text);
                    let end_out =
                        TextSize::try_from(self.output.len()).unwrap_or(TextSize::from(u32::MAX));
                    self.source_map.push([
                        SourceMapEntry {
                            source_offset: range.start(),
                            output_offset: start_out,
                        },
                        SourceMapEntry {
                            source_offset: range.end(),
                            output_offset: end_out,
                        },
                    ]);
                }
            }
            FormatElement::NoBreak => self.no_break = true,
            FormatElement::Space => {
                if !self.output.is_empty() && self.pending_newlines == 0 {
                    self.pending_space = true;
                }
            }
            FormatElement::Line(mode) => match mode {
                LineMode::Soft => {
                    if cmd.mode == PrintMode::Expanded {
                        self.schedule_break(1, cmd.indent, stack);
                    }
                }
                LineMode::SoftOrSpace => match cmd.mode {
                    PrintMode::Flat => {
                        if !self.output.is_empty() && self.pending_newlines == 0 {
                            self.pending_space = true;
                        }
                    }
                    PrintMode::Expanded => self.schedule_break(1, cmd.indent, stack),
                },
                LineMode::Hard => self.schedule_break(1, cmd.indent, stack),
                LineMode::Empty => self.schedule_break(2, cmd.indent, stack),
            },
            FormatElement::Group { content, expand } => {
                let mode = if *expand {
                    PrintMode::Expanded
                } else if cmd.mode == PrintMode::Flat || self.fits(content, cmd.indent, stack) {
                    PrintMode::Flat
                } else {
                    PrintMode::Expanded
                };
                stack.push(StackItem::Element(Command {
                    mode,
                    element: content,
                    ..cmd
                }));
            }
            FormatElement::Indent(inner) => {
                stack.push(StackItem::Element(Command {
                    indent: cmd.indent.saturating_add(1),
                    element: inner,
                    ..cmd
                }));
            }
            FormatElement::BestFitting(variants) => {
                self.select_best_fitting(variants, cmd, stack);
            }
            FormatElement::LineSuffix { content, .. } => {
                self.line_suffixes.push(Command {
                    element: content,
                    ..cmd
                });
            }
            FormatElement::LineSuffixBoundary => {
                if !self.line_suffixes.is_empty() {
                    self.schedule_break(1, cmd.indent, stack);
                }
            }
            FormatElement::List(items) => {
                for item in items.iter().rev() {
                    stack.push(StackItem::Element(Command {
                        element: item,
                        ..cmd
                    }));
                }
            }
        }
    }

    fn select_best_fitting(
        &mut self,
        variants: &'a [FormatElement],
        cmd: Command<'a>,
        stack: &mut Vec<StackItem<'a>>,
    ) {
        let Some((last, candidates)) = variants.split_last() else {
            return;
        };
        for variant in candidates {
            let mode = if !self.line_suffixes.is_empty() || self.contains_hard_break(variant) {
                PrintMode::Expanded
            } else {
                PrintMode::Flat
            };
            let candidate = Command {
                element: variant,
                mode,
                ..cmd
            };
            if cmd.settled || self.variant_fits(candidate, stack) {
                stack.push(StackItem::Element(Command {
                    settled: true,
                    ..candidate
                }));
                return;
            }
        }
        stack.push(StackItem::Element(Command {
            mode: PrintMode::Expanded,
            element: last,
            ..cmd
        }));
    }

    fn schedule_break(&mut self, newlines: u8, indent: u32, stack: &mut Vec<StackItem<'a>>) {
        self.pending_space = false;
        if self.line_suffixes.is_empty() {
            self.pending_newlines = self.pending_newlines.max(newlines);
            self.pending_indent = indent;
        } else {
            stack.push(StackItem::Newline { newlines, indent });
            Self::drain_line_suffixes(&mut self.line_suffixes, stack);
        }
    }

    fn drain_line_suffixes(suffixes: &mut Vec<Command<'a>>, stack: &mut Vec<StackItem<'a>>) {
        // Drain in reverse so the first queued suffix runs first (FIFO).
        while let Some(suffix) = suffixes.pop() {
            stack.push(StackItem::Element(suffix));
            // Each suffix can be a line comment. The next one must start
            // on its own line at the depth where it was queued.
            if !suffixes.is_empty() {
                stack.push(StackItem::Newline {
                    newlines: 1,
                    indent: suffix.indent,
                });
            }
        }
    }

    fn flush_pending(&mut self) {
        if std::mem::take(&mut self.no_break) {
            self.pending_newlines = 0;
            self.pending_space = false;
        }
        if self.pending_newlines > 0 {
            if !self.output.is_empty() {
                for _ in 0..self.pending_newlines {
                    self.output.push('\n');
                }
                self.write_indent(self.pending_indent);
            }
            self.pending_newlines = 0;
            self.pending_space = false;
        } else if self.pending_space {
            self.output.push(' ');
            self.column += 1;
            self.pending_space = false;
        }
    }

    fn write_indent(&mut self, level: u32) {
        let width = self.indent_width();
        match self.options.indent_style {
            IndentStyle::Spaces => {
                let count = level as usize * width;
                for _ in 0..count {
                    self.output.push(' ');
                }
                self.column = count;
            }
            IndentStyle::Tabs => {
                for _ in 0..level {
                    self.output.push('\t');
                }
                self.column = level as usize * width;
            }
        }
    }

    fn write_raw(&mut self, text: &str) {
        self.output.push_str(text);
        if let Some((_, tail)) = text.rsplit_once('\n') {
            self.column = display_width(tail, self.indent_width());
        } else {
            self.column += display_width(text, self.indent_width());
        }
    }

    fn current_start_column(&self) -> usize {
        if self.pending_newlines > 0 && !self.output.is_empty() {
            self.pending_indent as usize * self.indent_width()
        } else {
            self.column + usize::from(self.pending_space)
        }
    }

    /// Checks whether `candidate` fits flat on the current line together with
    /// any same-line continuation remaining on `outer_stack`.
    fn fits(
        &mut self,
        candidate: &'a FormatElement,
        indent: u32,
        outer_stack: &[StackItem<'a>],
    ) -> bool {
        let limit = self.line_width();
        let tab_width = self.indent_width();
        let mut col = self.current_start_column();
        if col > limit {
            return false;
        }

        self.measure_buf.clear();
        self.measure_buf.push((
            true,
            Command {
                indent,
                mode: PrintMode::Flat,
                settled: false,
                element: candidate,
            },
        ));
        let mut outer_idx = outer_stack.len();
        let mut seam = self.seam;
        if self.pending_newlines > 0 || self.pending_space {
            seam.part();
        }

        loop {
            while let Some((in_candidate, cmd)) = self.measure_buf.pop() {
                match cmd.element {
                    FormatElement::StaticText(_)
                    | FormatElement::SourceText { .. }
                    | FormatElement::Verbatim { .. } => {
                        let (text, joined) = measured_text(cmd.element, &mut seam);
                        col += usize::from(joined);
                        if let Some((first, _)) = text.split_once('\n') {
                            if in_candidate {
                                return false;
                            }
                            col += display_width(first, tab_width);
                            return col <= limit;
                        }
                        col += display_width(text, tab_width);
                        if col > limit {
                            return false;
                        }
                    }
                    FormatElement::NoBreak => {}
                    FormatElement::Space => {
                        seam.part();
                        col += 1;
                        if col > limit {
                            return false;
                        }
                    }
                    FormatElement::Line(mode) => match mode {
                        LineMode::Soft => {
                            if cmd.mode == PrintMode::Expanded {
                                return true;
                            }
                        }
                        LineMode::SoftOrSpace => match cmd.mode {
                            PrintMode::Flat => {
                                seam.part();
                                col += 1;
                                if col > limit {
                                    return false;
                                }
                            }
                            PrintMode::Expanded => return true,
                        },
                        LineMode::Hard | LineMode::Empty => {
                            if in_candidate {
                                return false;
                            }
                            return true;
                        }
                    },
                    FormatElement::Group { content, expand } => {
                        if in_candidate && *expand {
                            return false;
                        }
                        let mode = if *expand {
                            PrintMode::Expanded
                        } else {
                            cmd.mode
                        };
                        self.measure_buf.push((
                            in_candidate,
                            Command {
                                mode,
                                element: content,
                                ..cmd
                            },
                        ));
                    }
                    FormatElement::Indent(inner) => {
                        self.measure_buf.push((
                            in_candidate,
                            Command {
                                indent: cmd.indent.saturating_add(1),
                                element: inner,
                                ..cmd
                            },
                        ));
                    }
                    FormatElement::BestFitting(variants) => {
                        if let Some(first) = variants.first() {
                            self.measure_buf.push((
                                in_candidate,
                                Command {
                                    element: first,
                                    ..cmd
                                },
                            ));
                        }
                    }
                    FormatElement::LineSuffix { content, inline } => {
                        if in_candidate {
                            return false;
                        }
                        if *inline {
                            self.measure_buf.push((
                                false,
                                Command {
                                    element: content,
                                    ..cmd
                                },
                            ));
                        }
                    }
                    FormatElement::LineSuffixBoundary => {
                        if !self.line_suffixes.is_empty() {
                            return !in_candidate;
                        }
                    }
                    FormatElement::List(items) => {
                        for item in items.iter().rev() {
                            self.measure_buf.push((
                                in_candidate,
                                Command {
                                    element: item,
                                    ..cmd
                                },
                            ));
                        }
                    }
                }
            }

            if outer_idx == 0 {
                return true;
            }
            outer_idx -= 1;
            match outer_stack[outer_idx] {
                StackItem::Newline { .. } => return true,
                StackItem::Element(outer_cmd) => self.measure_buf.push((false, outer_cmd)),
            }
        }
    }

    /// Measure every line of a candidate and the continuation on its final
    /// line. Even a flat candidate can have a suffix in the continuation.
    fn variant_fits(&mut self, candidate: Command<'a>, outer_stack: &[StackItem<'a>]) -> bool {
        let limit = self.line_width();
        let tab_width = self.indent_width();
        let mut col = self.current_start_column();
        if col > limit {
            return false;
        }

        let mut stack = vec![StackItem::Element(candidate)];
        let mut suffixes = self.line_suffixes.clone();
        let mut outer = outer_stack;
        let mut in_variant = true;
        let mut line_start = self.pending_newlines > 0;
        let mut pending_space = false;
        let mut seam = self.seam;
        if line_start || self.pending_space {
            seam.part();
        }

        loop {
            let item = if let Some(item) = stack.pop() {
                item
            } else if let Some((item, rest)) = outer.split_last() {
                in_variant = false;
                outer = rest;
                *item
            } else if !suffixes.is_empty() {
                in_variant = true;
                Self::drain_line_suffixes(&mut suffixes, &mut stack);
                continue;
            } else {
                return true;
            };
            let cmd = match item {
                StackItem::Newline { indent, .. } => {
                    // A continuation ends at its first break. Finish measuring
                    // the queued suffixes, including their own intervening lines.
                    if !in_variant {
                        stack.clear();
                        outer = &[];
                        in_variant = true;
                    }
                    if !suffixes.is_empty() {
                        stack.push(item);
                        Self::drain_line_suffixes(&mut suffixes, &mut stack);
                        continue;
                    }
                    col = indent as usize * tab_width;
                    pending_space = false;
                    line_start = true;
                    continue;
                }
                StackItem::Element(cmd) => cmd,
            };
            let (text, joined) = match cmd.element {
                FormatElement::StaticText(_)
                | FormatElement::SourceText { .. }
                | FormatElement::Verbatim { .. } => {
                    if pending_space || line_start {
                        seam.part();
                    }
                    measured_text(cmd.element, &mut seam)
                }
                FormatElement::NoBreak => continue,
                FormatElement::Space => {
                    pending_space = !line_start;
                    continue;
                }
                FormatElement::Line(LineMode::Soft) if cmd.mode == PrintMode::Flat => continue,
                FormatElement::Line(LineMode::SoftOrSpace) if cmd.mode == PrintMode::Flat => {
                    pending_space = !line_start;
                    continue;
                }
                FormatElement::LineSuffixBoundary if suffixes.is_empty() => continue,
                FormatElement::Line(_) | FormatElement::LineSuffixBoundary => {
                    stack.push(StackItem::Newline {
                        newlines: 1,
                        indent: cmd.indent,
                    });
                    continue;
                }
                FormatElement::Group { content, expand } => {
                    let mode = if *expand || (in_variant && self.contains_hard_break(content)) {
                        PrintMode::Expanded
                    } else if in_variant {
                        PrintMode::Flat
                    } else {
                        cmd.mode
                    };
                    stack.push(StackItem::Element(Command {
                        mode,
                        element: content,
                        ..cmd
                    }));
                    continue;
                }
                FormatElement::Indent(inner) => {
                    stack.push(StackItem::Element(Command {
                        indent: cmd.indent.saturating_add(1),
                        element: inner,
                        ..cmd
                    }));
                    continue;
                }
                FormatElement::BestFitting(variants) => {
                    if let Some(first) = variants.first() {
                        stack.push(StackItem::Element(Command {
                            element: first,
                            ..cmd
                        }));
                    }
                    continue;
                }
                FormatElement::LineSuffix { content, .. } => {
                    suffixes.push(Command {
                        element: content,
                        ..cmd
                    });
                    continue;
                }
                FormatElement::List(items) => {
                    stack.extend(
                        items
                            .iter()
                            .rev()
                            .map(|element| StackItem::Element(Command { element, ..cmd })),
                    );
                    continue;
                }
            };
            if text.is_empty() {
                continue;
            }
            // Only a separator may print ahead of a comment queued before it.
            if in_variant && !suffixes.is_empty() && !matches!(text, "," | ";") {
                return false;
            }
            col += usize::from(pending_space || joined);
            pending_space = false;
            line_start = false;
            if !in_variant && let Some((first, _)) = text.split_once('\n') {
                col += display_width(first, tab_width);
                stack.clear();
                outer = &[];
                if col > limit {
                    return false;
                }
            } else if !measure_possibly_multiline(text, &mut col, limit, tab_width) {
                return false;
            }
        }
    }

    /// Whether `root` breaks a line whatever the width: a `Hard` or `Empty`
    /// break, an expanded group, a line comment, or a multi-line text.
    ///
    /// The answer for each element inside `root` is kept, so nested groups
    /// don't search their content again.
    fn contains_hard_break(&mut self, root: &'a FormatElement) -> bool {
        if let Some(&known) = self.breaks.get(&std::ptr::from_ref(root)) {
            return known;
        }
        // Parents come before their children, so walking the list backwards
        // passes each answer up.
        let mut order = vec![(root, 0, false)];
        let mut next = 0;
        while let Some(&(element, ..)) = order.get(next) {
            let mut breaks = false;
            let mut visit =
                |child: &'a FormatElement| match self.breaks.get(&std::ptr::from_ref(child)) {
                    Some(&known) => breaks |= known,
                    None => order.push((child, next, false)),
                };
            match element {
                FormatElement::Line(LineMode::Hard | LineMode::Empty)
                | FormatElement::LineSuffix { inline: false, .. }
                | FormatElement::Group { expand: true, .. } => breaks = true,
                FormatElement::StaticText(text) => breaks = text.contains('\n'),
                FormatElement::SourceText { text, .. } | FormatElement::Verbatim { text, .. } => {
                    breaks = text.contains('\n');
                }
                FormatElement::Group { content, .. } | FormatElement::Indent(content) => {
                    visit(content);
                }
                FormatElement::BestFitting(variants) => {
                    variants.first().into_iter().for_each(visit);
                }
                FormatElement::List(items) => items.iter().for_each(visit),
                FormatElement::Space
                | FormatElement::NoBreak
                | FormatElement::LineSuffix { inline: true, .. }
                | FormatElement::LineSuffixBoundary
                | FormatElement::Line(LineMode::Soft | LineMode::SoftOrSpace) => {}
            }
            order[next].2 = breaks;
            next += 1;
        }
        while let Some((element, parent, breaks)) = order.pop() {
            if matches!(
                element,
                FormatElement::Group { .. }
                    | FormatElement::Indent(_)
                    | FormatElement::BestFitting(_)
                    | FormatElement::List(_)
            ) {
                self.breaks.insert(std::ptr::from_ref(element), breaks);
            }
            if order.is_empty() {
                return breaks;
            }
            order[parent].2 |= breaks;
        }
        false
    }

    fn finish(mut self) -> Printed {
        // A delayed suffix can print after punctuation that follows it in the
        // source. Sort whole spans so adjacent tokens keep their own endpoints.
        self.source_map
            .sort_unstable_by_key(|[start, _]| start.source_offset);
        Printed {
            code: self.output,
            source_map: self.source_map.into_flattened(),
        }
    }
}

/// The text of a text element, and whether it needs a space in front of it.
fn measured_text<'a>(element: &'a FormatElement, seam: &mut Seam<'a>) -> (&'a str, bool) {
    match element {
        FormatElement::SourceText { text, range } | FormatElement::Verbatim { text, range }
            if !text.is_empty() =>
        {
            (text, seam.joins(text, *range))
        }
        FormatElement::StaticText(text) => {
            seam.part();
            (text, false)
        }
        _ => ("", false),
    }
}

/// Visual column width of a single-line string slice.
fn display_width(text: &str, tab_width: usize) -> usize {
    let mut width = 0usize;
    for ch in text.chars() {
        width += if ch == '\t' { tab_width } else { 1 };
    }
    width
}

/// Measures `text` (possibly containing newlines) against `limit`, updating
/// `col` to the column after the final line.
fn measure_possibly_multiline(text: &str, col: &mut usize, limit: usize, tab_width: usize) -> bool {
    let mut lines = text.split('\n');
    if let Some(first) = lines.next() {
        *col += display_width(first, tab_width);
        if *col > limit {
            return false;
        }
    }
    for line in lines {
        *col = display_width(line, tab_width);
        if *col > limit {
            return false;
        }
    }
    true
}
