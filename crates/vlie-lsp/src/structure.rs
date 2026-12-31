// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The structure requests, adapted from `vlie-service` (ADR-0446, SPC-0282).
//!
//! Each handler resolves the document to a file on the main loop, then runs
//! the service function and converts its byte ranges on a snapshot.

use gen_lsp_types::{
    BaseSymbolInformation, DocumentHighlight, DocumentHighlightKind, DocumentHighlightRequest,
    DocumentLink, DocumentLinkRequest, DocumentLinkResolveRequest, DocumentSymbol,
    DocumentSymbolRequest, DocumentSymbolResponse, FoldingRange, FoldingRangeKind,
    FoldingRangeRequest, LinkedEditingRangeRequest, LinkedEditingRanges, Location, SelectionRange,
    SelectionRangeRequest, SymbolInformation, SymbolKind, Uri,
};
use vlie_parser::LineIndex;
use vlie_salsa::{SourceFile, VlieDatabase};
use vlie_service::{FoldKind, LinkTarget, Symbol};

use crate::convert::Converter;
use crate::executor::on_document;
use crate::position::{Encoding, PositionCodec};
use crate::resolve::{ResolveData, ResolveItem};
use crate::router::Router;
use crate::server::ServerState;

/// A file's text, line index and the negotiated encoding, for converting
/// the service's byte ranges.
pub(crate) struct Text {
    text: std::sync::Arc<str>,
    lines: LineIndex,
    hash: std::sync::OnceLock<vlie_common::ContentHash>,
    pub(crate) encoding: Encoding,
}

impl Text {
    pub(crate) fn of(db: &VlieDatabase, file: SourceFile, encoding: Encoding) -> Text {
        Text::new(file.content(db).clone(), encoding)
    }

    /// The text of a document the workspace doesn't hold, such as a
    /// library class's.
    pub(crate) fn new(text: std::sync::Arc<str>, encoding: Encoding) -> Text {
        let lines = LineIndex::new(&text);
        Text {
            text,
            lines,
            hash: std::sync::OnceLock::new(),
            encoding,
        }
    }

    /// The hash of the exact text that the ranges are converted against.
    pub(crate) fn content_hash(&self) -> vlie_common::ContentHash {
        *self
            .hash
            .get_or_init(|| vlie_common::ContentHash::of(&self.text))
    }

    fn codec(&self) -> PositionCodec<'_> {
        PositionCodec::new(self.encoding, &self.text, &self.lines)
    }

    pub(crate) fn range(&self, range: rowan::TextRange) -> gen_lsp_types::Range {
        self.codec()
            .range(u32::from(range.start()), u32::from(range.end()))
    }

    /// The length of `range` in the negotiated encoding's code units.
    pub(crate) fn units(&self, range: rowan::TextRange) -> u32 {
        self.codec()
            .units(u32::from(range.start()), u32::from(range.end()))
    }

    pub(crate) fn offset(&self, position: gen_lsp_types::Position) -> rowan::TextSize {
        self.codec().offset(position).into()
    }

    pub(crate) fn slice(&self, range: rowan::TextRange) -> &str {
        let start = usize::from(range.start());
        let end = usize::from(range.end()).min(self.text.len());
        self.text.get(start..end).unwrap_or_default()
    }

    /// `range` cut at each line break, for a client that takes no token
    /// spanning lines. The breaks themselves are left out.
    pub(crate) fn line_pieces(&self, range: rowan::TextRange) -> Vec<rowan::TextRange> {
        let start = usize::from(range.start());
        let end = usize::from(range.end()).min(self.text.len());
        let mut pieces = Vec::new();
        let Some(bytes) = self.text.as_bytes().get(start..end) else {
            return pieces;
        };
        let mut from = start;
        for (i, byte) in bytes.iter().enumerate() {
            if matches!(*byte, b'\r' | b'\n') {
                let to = start + i;
                if to < from {
                    // The LF of a CRLF break already consumed with CR.
                    continue;
                }
                if to > from {
                    pieces.push(span(from, to));
                }
                from = to + 1;
                if *byte == b'\r' && bytes.get(i + 1) == Some(&b'\n') {
                    from += 1;
                }
            }
        }
        if end > from {
            pieces.push(span(from, end));
        }
        pieces
    }
}

fn span(from: usize, to: usize) -> rowan::TextRange {
    let size = |n: usize| rowan::TextSize::from(u32::try_from(n).unwrap_or(u32::MAX));
    rowan::TextRange::new(size(from), size(to))
}

pub(crate) fn symbol_kind(kind: vlie_service::SymbolKind) -> SymbolKind {
    use vlie_service::SymbolKind as S;
    match kind {
        S::Class | S::Record => SymbolKind::Class,
        S::Interface | S::Annotation => SymbolKind::Interface,
        S::Enum => SymbolKind::Enum,
        S::Object => SymbolKind::Object,
        S::Method => SymbolKind::Method,
        S::Constructor => SymbolKind::Constructor,
        S::Field => SymbolKind::Field,
        S::Property => SymbolKind::Property,
        S::EnumConstant => SymbolKind::EnumMember,
        S::Function => SymbolKind::Function,
        S::TypeAlias => SymbolKind::TypeParameter,
        S::Module => SymbolKind::Module,
    }
}

/// The capability filter turns the deprecated `deprecated` flag into the
/// tag for a client that supports tags, and keeps the flag for one that
/// doesn't, so the symbol carries the flag alone here (REQ-9820).
#[expect(
    deprecated,
    reason = "REQ-9820 keeps the deprecated `deprecated` flag for a client without symbol tags"
)]
fn hierarchical(symbol: &Symbol, text: &Text) -> DocumentSymbol {
    DocumentSymbol {
        name: symbol.name.to_string(),
        detail: None,
        kind: symbol_kind(symbol.kind),
        tags: None,
        deprecated: symbol.deprecated.then_some(true),
        range: text.range(symbol.range),
        selection_range: text.range(symbol.selection_range),
        children: Some(
            symbol
                .children
                .iter()
                .map(|child| hierarchical(child, text))
                .collect(),
        ),
    }
}

fn flat(
    symbol: &Symbol,
    container: Option<&str>,
    uri: &Uri,
    text: &Text,
    out: &mut Vec<SymbolInformation>,
) {
    #[expect(
        deprecated,
        reason = "REQ-9820 keeps the deprecated `deprecated` flag for a client without symbol tags"
    )]
    out.push(SymbolInformation {
        deprecated: symbol.deprecated.then_some(true),
        location: Location {
            uri: uri.clone(),
            range: text.range(symbol.range),
        },
        base_symbol_information: BaseSymbolInformation {
            name: symbol.name.to_string(),
            kind: symbol_kind(symbol.kind),
            tags: None,
            container_name: container.map(str::to_owned),
        },
    });
    for child in &symbol.children {
        flat(child, Some(symbol.name.as_str()), uri, text, out);
    }
}

/// Register the structure handlers.
pub fn register(router: &mut Router<ServerState>) {
    router
        .request::<DocumentSymbolRequest, _>(|state, params| {
            let hierarchy = state
                .client
                .filter()
                .negotiated()
                .hierarchical_document_symbols;
            let uri = params.text_document.uri;
            let answer_uri = uri.clone();
            on_document::<DocumentSymbolRequest, _, _>(
                state,
                &uri,
                None,
                move |db, document, text| {
                    let symbols = vlie_service::document_symbols(db, &document.syntax());
                    Some(if hierarchy {
                        DocumentSymbolResponse::DocumentSymbolList(
                            symbols.iter().map(|s| hierarchical(s, text)).collect(),
                        )
                    } else {
                        let mut out = Vec::new();
                        for symbol in &symbols {
                            flat(symbol, None, &answer_uri, text, &mut out);
                        }
                        DocumentSymbolResponse::SymbolInformationList(out)
                    })
                },
            )
        })
        .request::<FoldingRangeRequest, _>(|state, params| {
            let negotiated = state.client.filter().negotiated();
            let line_only = negotiated.folding_line_only;
            let limit = negotiated.folding_range_limit.unwrap_or(usize::MAX);
            let uri = params.text_document.uri;
            on_document::<FoldingRangeRequest, _, _>(
                state,
                &uri,
                None,
                move |db, document, text| {
                    if limit == 0 {
                        return Some(Vec::new());
                    }
                    let folds = vlie_service::folding_ranges(db, &document.syntax())
                        .into_iter()
                        .filter_map(|fold| {
                            let range = text.range(fold.range);
                            // A block keeps its last line, the closing brace, in
                            // view.
                            let end_line = match fold.kind {
                                FoldKind::Block => range.end.line.checked_sub(1)?,
                                _ => range.end.line,
                            };
                            (end_line > range.start.line).then(|| FoldingRange {
                                start_line: range.start.line,
                                start_character: (!line_only).then_some(range.start.character),
                                end_line,
                                end_character: None,
                                kind: match fold.kind {
                                    FoldKind::Comment => Some(FoldingRangeKind::Comment),
                                    FoldKind::Imports => Some(FoldingRangeKind::Imports),
                                    FoldKind::Block => None,
                                },
                                collapsed_text: None,
                            })
                        })
                        .take(limit)
                        .collect();
                    Some(folds)
                },
            )
        })
        .request::<SelectionRangeRequest, _>(|state, params| {
            let uri = params.text_document.uri;
            let positions = params.positions;
            on_document::<SelectionRangeRequest, _, _>(
                state,
                &uri,
                None,
                move |db, document, text| {
                    let offsets: Vec<rowan::TextSize> =
                        positions.iter().map(|p| text.offset(*p)).collect();
                    let chains = vlie_service::selection_ranges(db, &document.syntax(), &offsets);
                    let ranges = chains
                        .into_iter()
                        .map(|chain| {
                            let mut parent: Option<Box<SelectionRange>> = None;
                            for range in chain.iter().rev() {
                                parent = Some(Box::new(SelectionRange {
                                    range: text.range(*range),
                                    parent,
                                }));
                            }
                            parent.map_or(
                                SelectionRange {
                                    range: text.range(rowan::TextRange::empty(0.into())),
                                    parent: None,
                                },
                                |b| *b,
                            )
                        })
                        .collect();
                    Some(ranges)
                },
            )
        })
        .request::<DocumentHighlightRequest, _>(|state, params| {
            let at = params.text_document_position_params;
            on_document::<DocumentHighlightRequest, _, _>(
                state,
                &at.text_document.uri,
                None,
                move |db, document, text| {
                    let offset = text.offset(at.position);
                    let ranges = vlie_service::highlights(db, &document.syntax(), offset);
                    Some(
                        ranges
                            .into_iter()
                            .map(|range| DocumentHighlight {
                                range: text.range(range),
                                kind: Some(DocumentHighlightKind::Text),
                            })
                            .collect(),
                    )
                },
            )
        })
        .request::<DocumentLinkRequest, _>(|state, params| {
            let uri = params.text_document.uri;
            let source = uri.clone();
            on_document::<DocumentLinkRequest, _, _>(
                state,
                &uri,
                None,
                move |db, document, text| {
                    let mut hash = None;
                    let links = vlie_service::document_links(db, &document.syntax())
                        .into_iter()
                        .map(|(range, target)| {
                            let (target, data) = match target {
                                LinkTarget::Url(url) => (Some(Uri(url.to_string())), None),
                                LinkTarget::Declaration => {
                                    let hash = hash.get_or_insert_with(|| {
                                        vlie_common::ContentHash::of(&text.text)
                                    });
                                    (
                                        None,
                                        ResolveData::new(&source, hash, ResolveItem::DocumentLink)
                                            .to_value(),
                                    )
                                }
                            };
                            DocumentLink {
                                range: text.range(range),
                                target,
                                tooltip: None,
                                data,
                            }
                        })
                        .collect();
                    Some(links)
                },
            )
        })
        .request::<DocumentLinkResolveRequest, _>(|state, mut link| {
            let uris = state.uri_mapper();
            let range = link.range;
            let resolved = ResolveData::from_value(link.data.as_ref())
                .filter(|data| link.target.is_none() && data.item == ResolveItem::DocumentLink)
                .map(|data| {
                    on_document::<DocumentLinkResolveRequest, _, _>(
                        state,
                        &data.document(),
                        None,
                        move |db, document, text| {
                            let file = document.workspace()?;
                            if !data.is_current(file.content(db)) {
                                return None;
                            }
                            let (start, end) = (text.offset(range.start), text.offset(range.end));
                            if start >= end {
                                return None;
                            }
                            let destination = vlie_service::structure::document_link_destination(
                                db,
                                file,
                                rowan::TextRange::new(start, end),
                            )?;
                            let mut converter = Converter::new(db, &uris, text.encoding);
                            destination_uri(&mut converter, &destination).map(Uri)
                        },
                    )
                });
            async move {
                if let Some(resolved) = resolved {
                    link.target = resolved.await?;
                }
                Ok(link)
            }
        })
        .request::<LinkedEditingRangeRequest, _>(|state, params| {
            let at = params.text_document_position_params;
            on_document::<LinkedEditingRangeRequest, _, _>(
                state,
                &at.text_document.uri,
                None,
                move |db, document, text| {
                    let ranges = vlie_service::linked_label_ranges(
                        db,
                        &document.syntax(),
                        text.offset(at.position),
                    );
                    (ranges.len() > 1).then(|| LinkedEditingRanges {
                        ranges: ranges.into_iter().map(|r| text.range(r)).collect(),
                        word_pattern: None,
                    })
                },
            )
        });
}

/// `destination` as a URI with a one-based line and column fragment, which
/// a document link or a link in a hover opens.
pub(crate) fn destination_uri(
    converter: &mut Converter<'_>,
    destination: &vlie_service::Destination,
) -> Option<String> {
    let location = converter.location(destination).ok()??;
    let start = location.range.start;
    Some(format!(
        "{}#L{},{}",
        location.uri.0,
        start.line + 1,
        start.character + 1
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn document_hash_is_lazy_and_shared_by_converted_places() {
        let text = Text::new("class A {}".into(), Encoding::Utf16);
        assert!(text.hash.get().is_none());
        let hash = text.content_hash();
        assert_eq!(text.hash.get(), Some(&hash));
        assert_eq!(hash, vlie_common::ContentHash::of("class A {}"));
        assert_eq!(text.content_hash(), hash);
    }

    #[test]
    fn line_pieces_follow_line_index_newlines() {
        let text = Text::new("a\r\né\rb\nc".into(), Encoding::Utf16);
        let pieces = text.line_pieces(span(0, text.text.len()));
        assert_eq!(pieces, [span(0, 1), span(3, 5), span(6, 7), span(8, 9)]);
        for (line, piece) in pieces.into_iter().enumerate() {
            let range = text.range(piece);
            assert_eq!(range.start.line, line as u32);
            assert_eq!(range.end.line, range.start.line);
            assert_eq!(text.units(piece), 1);
        }
        assert!(text.line_pieces(span(10, 11)).is_empty());
    }
}
