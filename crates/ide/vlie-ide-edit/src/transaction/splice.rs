// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Splicing constructed nodes into a file's tree and laying out what changed
//! (`SPC-0350`, `REQ-8359`, `REQ-1442`).

use std::path::Path;

use rowan::{GreenNode, GreenToken, NodeOrToken, TextRange, TextSize};
use vlie_core::{FileId, Language};
use vlie_formatter::FormatOptions;
use vlie_formatter::range::is_statement_or_decl;
use vlie_formatter::splice::{SplicedRegion, format_splices, glues};
use vlie_parse_queries::{SyntaxElement, SyntaxNode, SyntaxToken};
use vlie_salsa::Db;
use vlie_syntax_kind::SyntaxKind;

use super::{RefactoringTransaction, TransactionError};

type GreenElement = NodeOrToken<GreenNode, GreenToken>;

/// One structural change to a file's tree.
///
/// Old nodes and anchors belong to the file's `full_cst` tree. A new node is a
/// constructed one or a node reused from a file.
#[derive(Clone, Debug)]
pub enum Splice {
    /// Put the new node in place of the old one. A node without tokens, such
    /// as an empty modifier list, stands for the slot before the next token.
    Replace(SyntaxNode, SyntaxNode),
    /// Put the new node before the anchor, and before the comments attached
    /// to an anchoring statement or declaration.
    InsertBefore(SyntaxElement, SyntaxNode),
    /// Put the new node after the anchor, and after the comments on the last
    /// line of an anchoring statement or declaration.
    InsertAfter(SyntaxElement, SyntaxNode),
    /// Remove the node. Comments around it stay.
    Delete(SyntaxNode),
}

/// Whether the formatter laid out what a splice recorded.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
#[must_use]
pub enum Layout {
    /// Every region carries the formatter's layout.
    Formatted,
    /// The formatter couldn't isolate a region, which is recorded as written.
    Unformatted,
}

/// A [`Splice`] as a replacement of the tokens at `cut`.
struct Change {
    /// The child indices leading to the node whose children change.
    path: Vec<usize>,
    cut: TextRange,
    new: Vec<GreenElement>,
    text: String,
    /// The empty node a replacement removes.
    slot: Option<usize>,
    delete: bool,
}

impl RefactoringTransaction {
    /// Apply `splices` to the tree of `file` and record one text edit for each
    /// spliced region, laid out by the formatter with `options`. Text outside
    /// the regions stays as it is (REQ-8359, REQ-1442).
    ///
    /// Inserting into or deleting from a comma-separated list adds or removes
    /// the comma.
    ///
    /// # Errors
    ///
    /// [`TransactionError::MissingFile`] for an unknown file,
    /// [`TransactionError::StaleContent`] for an old node that isn't in the
    /// file's current tree and [`TransactionError::Overlap`] for two splices
    /// of the same text.
    pub fn splice(
        &mut self,
        db: &dyn Db,
        file: FileId,
        splices: &[Splice],
        options: &FormatOptions,
    ) -> Result<Layout, TransactionError> {
        let source = db
            .lookup_file(file)
            .ok_or(TransactionError::MissingFile(file))?;
        let parse = vlie_parse_queries::queries::full_cst(db, source);
        let root = SyntaxNode::new_root(parse.green().clone());
        let original = source.content(db);

        let changes =
            changes(&root, original, splices).ok_or(TransactionError::StaleContent(file))?;
        let changes = ordered(file, original, changes)?;

        let mut tree = root;
        for change in changes.iter().rev() {
            tree = apply(&tree, change).ok_or(TransactionError::StaleContent(file))?;
        }
        let text = tree.text().to_string();

        // Where each change's text landed, and how far what follows it moved.
        let mut moved = 0i64;
        let mut regions = Vec::with_capacity(changes.len());
        for change in &changes {
            let start = shifted(change.cut.start(), moved);
            let added = change.text.trim_matches(char::is_whitespace);
            let lead = change.text.len() - change.text.trim_start().len();
            let start_of_text = start + TextSize::try_from(lead).unwrap_or_default();
            regions.push(SplicedRegion {
                range: TextRange::at(start_of_text, TextSize::of(added)),
                insertion: change.cut.is_empty(),
            });
            moved += i64::from(u32::from(TextSize::of(change.text.as_str())))
                - i64::from(u32::from(change.cut.len()));
        }

        let edits = format_splices(&tree, &text, &regions, source.language(db), options)
            .unwrap_or_else(|_| vec![None; regions.len()]);

        let mut layout = Layout::Formatted;
        for ((change, region), edit) in changes.iter().zip(&regions).zip(edits) {
            let (range, new_text) = match edit {
                Some(edit) => {
                    // A deletion's edit also covers whitespace beside the cut.
                    let before = region.range.start().checked_sub(edit.range.start());
                    let after = edit.range.end().checked_sub(region.range.end());
                    let (Some(before), Some(after)) = (before, after) else {
                        return Err(TransactionError::StaleContent(file));
                    };
                    let (Some(start), Some(end)) = (
                        change.cut.start().checked_sub(before),
                        change.cut.end().checked_add(after),
                    ) else {
                        return Err(TransactionError::StaleContent(file));
                    };
                    if usize::from(end) > original.len()
                        || !original.is_char_boundary(usize::from(start))
                        || !original.is_char_boundary(usize::from(end))
                    {
                        return Err(TransactionError::StaleContent(file));
                    }
                    let range = TextRange::new(start, end);
                    (range, around(&change.text, &edit.new_text))
                }
                None => {
                    layout = Layout::Unformatted;
                    (change.cut, unformatted(original, change))
                }
            };
            if original.get(usize::from(range.start())..usize::from(range.end()))
                != Some(new_text.as_str())
            {
                self.edit(db, file, range, new_text)?;
            }
        }
        Ok(layout)
    }

    /// Create the file at `path` from the constructed `root`, formatted whole
    /// with `options`.
    pub fn create(
        &mut self,
        path: impl Into<String>,
        root: &SyntaxNode,
        options: &FormatOptions,
    ) -> Layout {
        let path = path.into();
        let language = Path::new(&path)
            .extension()
            .and_then(|extension| extension.to_str())
            .map(Language::from_extension);
        let text = root.text().to_string();
        let printed = language.and_then(|language| {
            let file = as_source_file(root, language);
            vlie_formatter::format_node_with_source(&file, &text, language, options).ok()
        });
        let (text, layout) = match printed {
            Some(printed) => (printed.code, Layout::Formatted),
            None => (text, Layout::Unformatted),
        };
        self.creates.push((path, text));
        layout
    }
}

/// `root` as the tree of a whole file, which a single declaration isn't.
fn as_source_file(root: &SyntaxNode, language: Language) -> SyntaxNode {
    let kind = if language.is_kotlin() {
        SyntaxKind::KT_SOURCE_FILE
    } else {
        SyntaxKind::SOURCE_FILE
    };
    if root.kind() == kind {
        return root.clone();
    }
    let child: GreenElement = root.green().to_owned().into();
    let file = GreenNode::new(rowan::SyntaxKind(kind as u16), [child]);
    SyntaxNode::new_root(file)
}

fn shifted(offset: TextSize, by: i64) -> TextSize {
    TextSize::from(u32::try_from(i64::from(u32::from(offset)) + by).unwrap_or(u32::MAX))
}

/// `body` between the whitespace at the ends of `text`.
fn around(text: &str, body: &str) -> String {
    let lead = &text[..text.len() - text.trim_start().len()];
    let trail = &text[text.trim_end().len()..];
    if text.trim().is_empty() {
        body.to_owned()
    } else {
        format!("{lead}{body}{trail}")
    }
}

/// The text of `change` when the formatter has no layout for it, with a space
/// wherever it would join two words.
fn unformatted(original: &str, change: &Change) -> String {
    let before = &original[..usize::from(change.cut.start())];
    let after = &original[usize::from(change.cut.end())..];
    let mut text = change.text.clone();
    if text.is_empty() {
        if glues(before, after) {
            text.push(' ');
        }
        return text;
    }
    if glues(before, &text) {
        text.insert(0, ' ');
    }
    if glues(&text, after) {
        text.push(' ');
    }
    text
}

/// The changes in text order, with adjoining deletions joined.
fn ordered(
    file: FileId,
    original: &str,
    mut changes: Vec<Change>,
) -> Result<Vec<Change>, TransactionError> {
    changes.sort_by_key(|change| (change.cut.start(), change.cut.end()));
    let mut out: Vec<Change> = Vec::with_capacity(changes.len());
    for change in changes {
        if let Some(last) = out.last_mut() {
            let between = original
                .get(usize::from(last.cut.end())..usize::from(change.cut.start()))
                .map(str::trim);
            let joined = last.delete
                && change.delete
                && last.path == change.path
                && between.is_none_or(str::is_empty);
            if joined {
                last.cut = last.cut.cover(change.cut);
                continue;
            }
            let same_point = last.cut.is_empty() && last.cut == change.cut;
            if change.cut.start() < last.cut.end() || same_point {
                return Err(TransactionError::Overlap {
                    file,
                    first: last.cut,
                    second: change.cut,
                });
            }
        }
        out.push(change);
    }
    Ok(out)
}

/// `splices` as changes to the tree at `root`, whose text is `text`, or
/// `None` when an old node is not part of it.
fn changes(root: &SyntaxNode, text: &str, splices: &[Splice]) -> Option<Vec<Change>> {
    let owned = |node: &SyntaxNode| {
        node.ancestors().last().is_some_and(|top| {
            let (top, root) = (top.green(), root.green());
            std::ptr::eq(top, root) || top == root
        })
    };
    let mut deleted = Vec::new();
    for splice in splices {
        if let Splice::Delete(node) = splice {
            deleted.push(node.clone());
        }
    }
    let mut out = Vec::with_capacity(splices.len());
    for splice in splices {
        let change = match splice {
            Splice::Replace(old, new) => {
                if !owned(old) {
                    return None;
                }
                let parent = old.parent()?;
                let new = trimmed(new);
                match significant(&old.clone().into()) {
                    Some(cut) => change(&parent, cut, vec![new.into()], None),
                    None => {
                        let next = following(old).find(|token| !token.kind().is_trivia());
                        let at = next
                            .map_or(root.text_range().end(), |token| token.text_range().start());
                        let cut = TextRange::empty(at);
                        change(&parent, cut, vec![new.into()], Some(old.index()))
                    }
                }
            }
            Splice::InsertBefore(anchor, new) => {
                let parent = anchor.parent()?;
                if !owned(&parent) {
                    return None;
                }
                let start = significant(anchor)?.start();
                let at = if is_statement_or_decl(anchor.kind()) {
                    attached_start(root, start)
                } else {
                    start
                };
                let mut new: Vec<GreenElement> = vec![trimmed(new).into()];
                if separates_with_commas(parent.kind()) && anchor.as_node().is_some() {
                    new.push(comma());
                }
                // A comment right after the new node would read as its trailing
                // comment, so the line break comes with the node.
                if at < start {
                    new.extend(line_break(text, at));
                }
                change(&parent, TextRange::empty(at), new, None)
            }
            Splice::InsertAfter(anchor, new) => {
                let parent = anchor.parent()?;
                if !owned(&parent) {
                    return None;
                }
                let mut at = significant(anchor)?.end();
                if let Some(delegate) = anchor.as_node().and_then(delegate_of) {
                    at = significant(&delegate.into())?.end();
                }
                if is_statement_or_decl(anchor.kind()) {
                    at = attached_end(root, at);
                }
                let mut new: Vec<GreenElement> = vec![trimmed(new).into()];
                if separates_with_commas(parent.kind()) && anchor.as_node().is_some() {
                    new.insert(0, comma());
                }
                change(&parent, TextRange::empty(at), new, None)
            }
            Splice::Delete(node) => {
                if !owned(node) {
                    return None;
                }
                let parent = node.parent()?;
                let mut cut = significant(&node.clone().into())?;
                if let Some(delegate) = delegate_of(node) {
                    cut = cut.cover(significant(&delegate.into())?);
                }
                // The comma is its own cut, so comments between it and the node
                // stay; `ordered` joins the two when only whitespace does.
                if separates_with_commas(parent.kind())
                    && let Some(comma) = comma_of(node, &deleted)
                {
                    out.push(Change {
                        delete: true,
                        ..change(&parent, comma.text_range(), Vec::new(), None)
                    });
                }
                Change {
                    delete: true,
                    ..change(&parent, cut, Vec::new(), None)
                }
            }
        };
        out.push(change);
    }
    Some(out)
}

/// A change of the children of `parent`, or of the closest ancestor that
/// reaches the end of `cut`.
fn change(
    parent: &SyntaxNode,
    cut: TextRange,
    new: Vec<GreenElement>,
    slot: Option<usize>,
) -> Change {
    let holder = parent
        .ancestors()
        .find(|node| node.text_range().end() >= cut.end())
        .unwrap_or_else(|| parent.clone());
    let mut path: Vec<usize> = holder
        .ancestors()
        .filter(|node| node.parent().is_some())
        .map(|node| node.index())
        .collect();
    path.reverse();
    let mut text = String::new();
    for element in &new {
        match element {
            NodeOrToken::Node(node) => {
                text.push_str(&SyntaxNode::new_root(node.clone()).text().to_string());
            }
            NodeOrToken::Token(token) => text.push_str(token.text()),
        }
    }
    Change {
        path,
        cut,
        new,
        text,
        slot,
        delete: false,
    }
}

/// The tree at `root` with `change` made.
fn apply(root: &SyntaxNode, change: &Change) -> Option<SyntaxNode> {
    let mut node = root.clone();
    for &index in &change.path {
        node = node
            .children_with_tokens()
            .nth(index)
            .and_then(NodeOrToken::into_node)?;
    }
    let cut = change.cut;
    let mut children: Vec<GreenElement> = Vec::new();
    let mut inserted = false;
    let insert = |children: &mut Vec<GreenElement>, inserted: &mut bool| {
        if !std::mem::replace(inserted, true) {
            children.extend(change.new.iter().cloned());
        }
    };
    for child in node.children_with_tokens() {
        if change.slot == Some(child.index()) {
            continue;
        }
        let range = child.text_range();
        if range.end() <= cut.start() {
            children.push(green(&child));
        } else if range.start() >= cut.end() {
            insert(&mut children, &mut inserted);
            children.push(green(&child));
        } else if let NodeOrToken::Node(child) = child {
            // The child straddles the cut: its leading trivia moves up, ahead
            // of the new elements, and what follows the cut stays in it.
            children.extend(
                child
                    .descendants_with_tokens()
                    .filter_map(NodeOrToken::into_token)
                    .take_while(|token| token.text_range().end() <= cut.start())
                    .map(|token| green(&token.into())),
            );
            insert(&mut children, &mut inserted);
            if let Some(rest) = without_prefix(&child, cut.end()) {
                children.push(rest.into());
            }
        }
    }
    insert(&mut children, &mut inserted);
    let replacement = GreenNode::new(node.green().kind(), children);
    Some(SyntaxNode::new_root(node.replace_with(replacement)))
}

/// `node` without the tokens that end at or before `upto`, or `None` when
/// nothing is left.
fn without_prefix(node: &SyntaxNode, upto: TextSize) -> Option<GreenNode> {
    // Only the nodes on the path to the first kept token change.
    let mut spine = vec![node.clone()];
    while let Some(next) = spine.last().and_then(|node| {
        node.children_with_tokens()
            .find(|child| child.text_range().end() > upto)
            .and_then(NodeOrToken::into_node)
            .filter(|child| child.text_range().start() < upto)
    }) {
        spine.push(next);
    }
    let mut rebuilt: Option<GreenNode> = None;
    let mut below: Option<usize> = None;
    for node in spine.iter().rev() {
        let mut children = Vec::new();
        for child in node.children_with_tokens() {
            if below == Some(child.index()) {
                children.extend(rebuilt.take().map(GreenElement::from));
            } else if child.text_range().end() > upto {
                children.push(green(&child));
            }
        }
        below = Some(node.index());
        rebuilt = (!children.is_empty()).then(|| GreenNode::new(node.green().kind(), children));
    }
    rebuilt
}

fn green(element: &SyntaxElement) -> GreenElement {
    match element {
        NodeOrToken::Node(node) => NodeOrToken::Node(node.green().to_owned()),
        NodeOrToken::Token(token) => NodeOrToken::Token(token.green().to_owned()),
    }
}

/// `node` without the whitespace at its ends.
fn trimmed(node: &SyntaxNode) -> GreenNode {
    let blank =
        |token: &SyntaxToken| matches!(token.kind(), SyntaxKind::WHITESPACE | SyntaxKind::NEWLINE);
    let mut node = node.clone_subtree();
    loop {
        // `first_token` stops at an empty node, such as a modifier list.
        let mut tokens = node
            .descendants_with_tokens()
            .filter_map(NodeOrToken::into_token);
        let end = match tokens.next() {
            Some(first) if blank(&first) => Some(first),
            _ => tokens.last().filter(blank),
        };
        let Some((token, parent)) = end.and_then(|token| Some((token.clone(), token.parent()?)))
        else {
            return node.green().to_owned();
        };
        let replacement = parent.green().remove_child(token.index());
        node = SyntaxNode::new_root(parent.replace_with(replacement));
    }
}

/// From the first to the last token of `element` that isn't trivia.
fn significant(element: &SyntaxElement) -> Option<TextRange> {
    match element {
        NodeOrToken::Token(token) => Some(token.text_range()),
        NodeOrToken::Node(node) => {
            let mut tokens = node
                .descendants_with_tokens()
                .filter_map(NodeOrToken::into_token)
                .filter(|token| !token.kind().is_trivia());
            let first = tokens.next()?.text_range();
            Some(
                tokens
                    .last()
                    .map_or(first, |last| first.cover(last.text_range())),
            )
        }
    }
}

fn following(node: &SyntaxNode) -> impl Iterator<Item = SyntaxToken> {
    let first = node
        .ancestors()
        .find_map(|node| node.next_sibling_or_token())
        .and_then(|next| match next {
            NodeOrToken::Node(node) => node.first_token(),
            NodeOrToken::Token(token) => Some(token),
        });
    std::iter::successors(first, SyntaxToken::next_token)
}

/// Where the comments attached above the token at `start` begin.
fn attached_start(root: &SyntaxNode, start: TextSize) -> TextSize {
    let mut at = start;
    let mut newlines = 0;
    let mut comment = None;
    let mut token = vlie_parse_queries::positioning::token_at_offset(root, start)
        .right_biased()
        .and_then(|token| token.prev_token());
    while let Some(current) = token {
        match current.kind() {
            SyntaxKind::WHITESPACE => {}
            SyntaxKind::NEWLINE => {
                newlines += 1;
                // A comment after code on its line belongs to that code.
                at = comment.take().unwrap_or(at);
                if newlines > 1 {
                    break;
                }
            }
            kind if kind.is_trivia() => {
                newlines = 0;
                comment = Some(current.text_range().start());
            }
            _ => return at,
        }
        token = current.prev_token();
    }
    comment.unwrap_or(at)
}

/// Where the comments after the token ending at `end`, on its line, end.
fn attached_end(root: &SyntaxNode, end: TextSize) -> TextSize {
    let mut at = end;
    let mut token = vlie_parse_queries::positioning::token_at_offset(root, end)
        .left_biased()
        .and_then(|token| token.next_token());
    while let Some(current) = token {
        match current.kind() {
            SyntaxKind::WHITESPACE => {}
            SyntaxKind::NEWLINE => break,
            kind if kind.is_trivia() => at = current.text_range().end(),
            _ => break,
        }
        token = current.next_token();
    }
    at
}

fn token(kind: SyntaxKind, text: &str) -> GreenElement {
    GreenToken::new(rowan::SyntaxKind(kind as u16), text).into()
}

fn comma() -> GreenElement {
    token(SyntaxKind::COMMA, ",")
}

/// A line break with the indentation of the line holding `offset`.
fn line_break(text: &str, offset: TextSize) -> Vec<GreenElement> {
    let eol = vlie_formatter::line_ending(text);
    let line = &text[..usize::from(offset)];
    let line = line.rsplit('\n').next().unwrap_or_default();
    let indent = &line[..line.len() - line.trim_start_matches([' ', '\t']).len()];
    let mut out = vec![token(SyntaxKind::NEWLINE, eol)];
    if !indent.is_empty() {
        out.push(token(SyntaxKind::WHITESPACE, indent));
    }
    out
}

/// The expression a Kotlin supertype `node` delegates to with `by`, which the
/// tree holds beside it.
fn delegate_of(node: &SyntaxNode) -> Option<SyntaxNode> {
    node.siblings_with_tokens(rowan::Direction::Next)
        .skip(1)
        .find(|element| !element.kind().is_trivia())
        .and_then(NodeOrToken::into_token)
        .filter(|token| token.text() == "by")?;
    node.next_sibling()
}

/// The comma that goes with the deleted `node`: the one after it, separator or
/// trailing, or else for a last element the one after the closest element that
/// stays.
fn comma_of(node: &SyntaxNode, deleted: &[SyntaxNode]) -> Option<SyntaxToken> {
    let comma_after = |node: &SyntaxNode| {
        node.siblings_with_tokens(rowan::Direction::Next)
            .skip(1)
            .filter_map(NodeOrToken::into_token)
            .find(|token| token.kind() == SyntaxKind::COMMA)
    };
    comma_after(node).or_else(|| {
        std::iter::successors(node.prev_sibling(), SyntaxNode::prev_sibling)
            .find(|sibling| !deleted.contains(sibling))
            .and_then(|survivor| comma_after(&survivor))
    })
}

fn separates_with_commas(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::PARAM_LIST
            | SyntaxKind::ARG_LIST
            | SyntaxKind::TYPE_PARAM_LIST
            | SyntaxKind::TYPE_ARG_LIST
            | SyntaxKind::THROWS_LIST
            | SyntaxKind::IMPLEMENTS_LIST
            | SyntaxKind::EXTENDS_LIST
            | SyntaxKind::PERMITS_LIST
            | SyntaxKind::KT_PARAM_LIST
            | SyntaxKind::KT_CLASS_PARAM_LIST
            | SyntaxKind::KT_VALUE_ARG_LIST
            | SyntaxKind::KT_TYPE_ARG_LIST
            | SyntaxKind::KT_TYPE_PARAM_LIST
            | SyntaxKind::KT_LAMBDA_PARAM_LIST
            | SyntaxKind::KT_SUPER_TYPE_LIST
    )
}
