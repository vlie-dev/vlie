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
//!   line break or end of file; and
//! - byte-for-byte emission of [`FormatElement::Verbatim`] regions.

use text_size::TextSize;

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
    element: &'a FormatElement,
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
    line_suffixes: Vec<Command<'a>>,
    measure_buf: Vec<(bool, Command<'a>)>,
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
            line_suffixes: Vec::new(),
            measure_buf: Vec::new(),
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
                    self.write_text(text);
                }
            }
            FormatElement::SourceText { text, range } | FormatElement::Verbatim { text, range } => {
                if !text.is_empty() {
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
                    indent: cmd.indent,
                    mode,
                    element: content,
                }));
            }
            FormatElement::Indent(inner) => {
                stack.push(StackItem::Element(Command {
                    indent: cmd.indent.saturating_add(1),
                    mode: cmd.mode,
                    element: inner,
                }));
            }
            FormatElement::BestFitting(variants) => {
                self.select_best_fitting(variants, cmd, stack);
            }
            FormatElement::LineSuffix(inner) => {
                self.line_suffixes.push(Command {
                    indent: cmd.indent,
                    mode: cmd.mode,
                    element: inner,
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
                        indent: cmd.indent,
                        mode: cmd.mode,
                        element: item,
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
            let mode = if !self.line_suffixes.is_empty() || contains_hard_break(variant) {
                PrintMode::Expanded
            } else {
                PrintMode::Flat
            };
            let candidate = Command {
                element: variant,
                mode,
                ..cmd
            };
            if self.variant_fits(candidate, stack) {
                stack.push(StackItem::Element(candidate));
                return;
            }
        }
        stack.push(StackItem::Element(Command {
            indent: cmd.indent,
            mode: PrintMode::Expanded,
            element: last,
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

    fn write_text(&mut self, text: &str) {
        self.flush_pending();
        self.write_raw(text);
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
                element: candidate,
            },
        ));
        let mut outer_idx = outer_stack.len();

        loop {
            while let Some((in_candidate, cmd)) = self.measure_buf.pop() {
                match cmd.element {
                    FormatElement::StaticText(text) => {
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
                    FormatElement::SourceText { text, .. }
                    | FormatElement::Verbatim { text, .. } => {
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
                    FormatElement::Space => {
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
                                indent: cmd.indent,
                                mode,
                                element: content,
                            },
                        ));
                    }
                    FormatElement::Indent(inner) => {
                        self.measure_buf.push((
                            in_candidate,
                            Command {
                                indent: cmd.indent.saturating_add(1),
                                mode: cmd.mode,
                                element: inner,
                            },
                        ));
                    }
                    FormatElement::BestFitting(variants) => {
                        if let Some(first) = variants.first() {
                            self.measure_buf.push((
                                in_candidate,
                                Command {
                                    indent: cmd.indent,
                                    mode: cmd.mode,
                                    element: first,
                                },
                            ));
                        }
                    }
                    FormatElement::LineSuffix(_) => {
                        if in_candidate {
                            return false;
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
                                    indent: cmd.indent,
                                    mode: cmd.mode,
                                    element: item,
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
    fn variant_fits(&self, candidate: Command<'a>, outer_stack: &[StackItem<'a>]) -> bool {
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
            let text: &str = match cmd.element {
                FormatElement::StaticText(text) => text,
                FormatElement::SourceText { text, .. } | FormatElement::Verbatim { text, .. } => {
                    text
                }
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
                    let mode = if *expand || (in_variant && contains_hard_break(content)) {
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
                FormatElement::LineSuffix(inner) => {
                    suffixes.push(Command {
                        element: inner,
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
            if in_variant && !suffixes.is_empty() {
                return false;
            }
            col += usize::from(pending_space);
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

/// Returns whether `element` unconditionally breaks a line via a `Hard`/`Empty`
/// break, an explicitly expanded group, a `LineSuffix`, or a multi-line text.
fn contains_hard_break(element: &FormatElement) -> bool {
    let mut stack = vec![element];
    while let Some(cur) = stack.pop() {
        match cur {
            FormatElement::Line(LineMode::Hard | LineMode::Empty)
            | FormatElement::LineSuffix(_) => return true,
            FormatElement::Group { expand: true, .. } => return true,
            FormatElement::StaticText(text) if text.contains('\n') => return true,
            FormatElement::SourceText { text, .. } | FormatElement::Verbatim { text, .. }
                if text.contains('\n') =>
            {
                return true;
            }
            FormatElement::Group { content, .. } | FormatElement::Indent(content) => {
                stack.push(content);
            }
            FormatElement::BestFitting(variants) => {
                if let Some(first) = variants.first() {
                    stack.push(first);
                }
            }
            FormatElement::List(items) => stack.extend(items.iter()),
            FormatElement::StaticText(_)
            | FormatElement::SourceText { .. }
            | FormatElement::Verbatim { .. }
            | FormatElement::Space
            | FormatElement::LineSuffixBoundary
            | FormatElement::Line(LineMode::Soft | LineMode::SoftOrSpace) => {}
        }
    }
    false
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
