// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What a Java file's simple names mean under an import block, which a
//! rewrite of the block compares before it changes one (SPC-0370).

use rowan::TextRange;
use rustc_hash::FxHashSet;
use smol_str::SmolStr;
use vlie_item_tree::{ImportItem, Name};
use vlie_name_resolution::{FileImportMap, Namespace, ResolvedName, java_file_scope};
use vlie_parse_queries::{SyntaxNode, SyntaxToken};
use vlie_salsa::{Db, SourceFile};
use vlie_syntax_kind::SyntaxKind;

use super::{ImportBlock, ImportGroup};

/// The namespaces an import brings names into.
const NAMESPACES: [Namespace; 2] = [Namespace::Type, Namespace::Value];

/// A Java import declaration as data.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Decl {
    pub group: ImportGroup,
    /// The dotted path, ending in `.*` when it's on demand.
    pub path: SmolStr,
}

impl Decl {
    pub fn new(group: ImportGroup, path: impl Into<SmolStr>) -> Self {
        Self {
            group,
            path: path.into(),
        }
    }

    /// The package or type an on-demand import reads, or a single import's
    /// name is in.
    pub fn qualifier(&self) -> &str {
        self.path.rsplit_once('.').map_or("", |(q, _)| q)
    }

    /// The name a single import brings; `*` for an on-demand one.
    pub fn simple(&self) -> &str {
        self.path
            .rsplit_once('.')
            .map_or(self.path.as_str(), |(_, simple)| simple)
    }

    pub fn is_on_demand(&self) -> bool {
        self.path.ends_with(".*")
    }

    fn item(&self) -> ImportItem {
        let names = |path: &str| path.split('.').map(Name::new).collect::<Box<[_]>>();
        match self.group {
            ImportGroup::Module => ImportItem::Module {
                name: names(&self.path),
            },
            ImportGroup::Type => match self.path.strip_suffix(".*") {
                Some(owner) => ImportItem::Star { path: names(owner) },
                None => ImportItem::Named {
                    path: names(&self.path),
                    alias: None,
                },
            },
            ImportGroup::Static => match self.path.strip_suffix(".*") {
                Some(owner) => ImportItem::StaticStar { path: names(owner) },
                None => ImportItem::StaticNamed {
                    path: names(self.qualifier()),
                    member: Name::new(self.simple()),
                    alias: None,
                },
            },
        }
    }
}

/// The declarations of `block`, in source order.
pub fn declarations(block: &ImportBlock) -> Vec<Decl> {
    block
        .imports()
        .iter()
        .map(|import| Decl::new(import.group, import.path.clone()))
        .collect()
}

/// The import map of `file` with `decls` as its imports.
pub fn map_of<'db>(db: &'db dyn Db, file: SourceFile, decls: &[Decl]) -> FileImportMap<'db> {
    let items: Vec<ImportItem> = decls.iter().map(Decl::item).collect();
    vlie_name_resolution::import_map_with(db, file, &items)
}

/// Whether each of `names` means the same under `a` as under `b`.
pub fn same_meaning<'db>(
    db: &'db dyn Db,
    names: &FxHashSet<SmolStr>,
    a: &FileImportMap<'db>,
    b: &FileImportMap<'db>,
) -> bool {
    names.iter().all(|name| {
        NAMESPACES.into_iter().all(|ns| {
            let (before, after) = (
                java_file_scope(db, a, name, ns),
                java_file_scope(db, b, name, ns),
            );
            before.len() == after.len() && before.iter().all(|found| after.contains(found))
        })
    })
}

/// What the on-demand import `decl` of `file` supplies.
pub struct Supplier<'db> {
    /// The map of `decl` alone.
    only: FileImportMap<'db>,
    /// The map of no import, whose answers come from the file's package.
    none: FileImportMap<'db>,
}

impl<'db> Supplier<'db> {
    /// `None` when the package or type `decl` reads doesn't exist, so what
    /// it supplies is unknown.
    pub fn new(db: &'db dyn Db, file: SourceFile, decl: &Decl) -> Option<Self> {
        let mut only = map_of(db, file, std::slice::from_ref(decl));
        only.on_demand.truncate(only.first_implicit);
        let exists = match only.on_demand.first().map(|star| &star.source) {
            Some(vlie_name_resolution::StarImportSource::Package(_)) => {
                vlie_declaration_index::package_exists(
                    db,
                    file.language(db),
                    decl.path.strip_suffix(".*")?,
                )
            }
            Some(_) => true,
            None => false,
        };
        let mut none = map_of(db, file, &[]);
        none.on_demand.clear();
        exists.then_some(Self { only, none })
    }

    /// What the import offers for `name`.
    pub fn candidates(&self, db: &'db dyn Db, name: &str, ns: Namespace) -> Vec<ResolvedName<'db>> {
        java_file_scope(db, &self.only, name, ns)
            .into_iter()
            .collect()
    }

    /// Whether `name`, under the file's imports `full`, is what this import
    /// offers for it.
    pub fn supplies(&self, db: &'db dyn Db, full: &FileImportMap<'db>, name: &str) -> bool {
        NAMESPACES.into_iter().any(|ns| {
            let offered = self.candidates(db, name, ns);
            !offered.is_empty() && java_file_scope(db, &self.none, name, ns).is_empty() && {
                let meant = java_file_scope(db, full, name, ns);
                offered.iter().all(|found| meant.contains(found))
            }
        })
    }
}

/// The syntax tree of `file`.
pub fn root_of(db: &dyn Db, file: SourceFile) -> SyntaxNode {
    let parse = vlie_parse_queries::queries::full_cst(db, file);
    SyntaxNode::new_root(parse.green().clone())
}

/// The identifiers of `root` outside its import declarations and package
/// name that no `.` or `::` qualifies: those a file-scope lookup can answer.
/// The package declaration's annotations are among them.
pub fn unqualified_identifiers(root: &SyntaxNode) -> impl Iterator<Item = SyntaxToken> {
    let tokens = root
        .descendants_with_tokens()
        .filter_map(rowan::NodeOrToken::into_token)
        .filter(|token| !token.kind().is_trivia());
    let mut previous = None;
    tokens.filter(move |token| {
        let qualified = matches!(previous, Some(SyntaxKind::DOT | SyntaxKind::COLON_COLON));
        previous = Some(token.kind());
        token.kind() == SyntaxKind::IDENT
            && !qualified
            && !token
                .parent_ancestors()
                .take_while(|node| node.kind() != SyntaxKind::ANNOTATION)
                .any(|node| {
                    matches!(
                        node.kind(),
                        SyntaxKind::IMPORT_DECL
                            | SyntaxKind::IMPORT_MODULE_DECL
                            | SyntaxKind::PACKAGE_DECL
                    )
                })
    })
}

/// The names the documentation comments of `root` link to: every word of an
/// inline `{@link}` or `{@value}` tag, a `@see`, `@throws` or `@exception`
/// line and a Markdown `[reference]`.
fn documentation_names(root: &SyntaxNode, names: &mut FxHashSet<SmolStr>) {
    let comments = root
        .descendants_with_tokens()
        .filter_map(rowan::NodeOrToken::into_token)
        .filter(|token| {
            let text = token.text();
            text.starts_with("/**") || text.starts_with("///")
        });
    for comment in comments {
        let text = comment.text();
        let spans = [
            ("{@link", '}'),
            ("{@value", '}'),
            ("@see ", '\n'),
            ("@throws ", '\n'),
            ("@exception ", '\n'),
            ("[", ']'),
        ];
        for (open, close) in spans {
            for (at, _) in text.match_indices(open) {
                if open == "[" && !text.starts_with("///") {
                    continue;
                }
                let rest = &text[at + open.len()..];
                let reference = rest.split(close).next().unwrap_or_default();
                names.extend(
                    reference
                        .split(|c: char| !vlie_core::is_java_identifier_part(c))
                        .filter(|word| !word.is_empty())
                        .map(SmolStr::new),
                );
            }
        }
    }
}

/// Every name of `file` whose meaning a rewrite of the imports must keep.
pub fn looked_up_names(root: &SyntaxNode) -> FxHashSet<SmolStr> {
    let mut names: FxHashSet<SmolStr> = unqualified_identifiers(root)
        .map(|token| SmolStr::new(vlie_parse_queries::identifier_name(token.text())))
        .collect();
    documentation_names(root, &mut names);
    names
}

/// The simple names `file` uses something by: those the analysis resolved
/// unqualified, and those its documentation links to.
pub fn used_names(db: &dyn Db, file: SourceFile, root: &SyntaxNode) -> FxHashSet<SmolStr> {
    let index = vlie_ide_symbol_queries::references::file_references(db, file);
    let referenced: FxHashSet<TextRange> = index
        .iter()
        .flat_map(|(_, uses)| uses.iter().map(|&(range, _)| range))
        .collect();
    let mut names: FxHashSet<SmolStr> = unqualified_identifiers(root)
        .filter(|token| referenced.contains(&token.text_range()))
        .map(|token| SmolStr::new(vlie_parse_queries::identifier_name(token.text())))
        .collect();
    documentation_names(root, &mut names);
    names
}
