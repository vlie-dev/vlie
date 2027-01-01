// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The uses of Java fields that a renamed field would take from another field,
//! or lose to one (REQ-1452).

use rustc_hash::FxHashMap;
use salsa::Database as _;
use vlie_declaration_index::ClassViewKey;
use vlie_hir_queries::{Expr, ExprId, FunctionLoc};
use vlie_item_tree::MemberItem;
use vlie_parse_queries::{SyntaxNode, SyntaxToken};
use vlie_salsa::TypeId;
use vlie_syntax_kind::SyntaxKind;

use super::*;
use crate::cursor_scope::{bodies_around, cursor_scope};
use crate::implementation::{all_subtypes, all_supertypes, class_of};
use vlie_ide_symbol_queries::type_text::member_classes;

/// `new_name`, when a use of a variable would name another one after `symbol`,
/// a field, takes it. A field may hide one its class inherits, or a field or
/// local around a class that has it (JLS 8.3, 6.4.1), but these uses change
/// their meaning:
///
/// - one of the hidden variable through the class of `symbol` or a subtype;
/// - one of `symbol`, in `uses`, through a class that has a nearer field or
///   property `new_name`.
///
/// A simple name goes through the classes around it, innermost first, until
/// one has the field it names, and a qualified one through the class of what
/// stands before the dot.
pub(super) fn hiding<'db>(
    db: &'db VlieDatabase,
    view: ClassViewKey<'db>,
    symbol: &DefKind<'db>,
    new_name: &str,
    uses: &[(FileId, TextRange)],
) -> Option<SmolStr> {
    let DefKind::Field(field) = *symbol else {
        return None;
    };
    let owner = field.owner;
    let supertypes = all_supertypes(db, view, owner);
    let has =
        |view, class, owner| class == owner || all_supertypes(db, view, class).contains(&owner);
    let loses = |view, class| {
        let nearer = std::iter::once(class)
            .chain(all_supertypes(db, view, class))
            .filter(|class| *class != owner && !supertypes.contains(class))
            .any(|class| value(db, view, class, new_name).is_some());
        Through::field(nearer, has(view, class, owner))
    };
    if any_use_changes(db, uses, loses) {
        return Some(new_name.into());
    }
    let subtypes = all_subtypes(db, owner);
    let below: FxHashSet<_> = subtypes.iter().copied().collect();
    let mut hidden = supertypes.clone();
    let mut seen = FxHashSet::default();
    for class in std::iter::once(owner).chain(subtypes) {
        db.unwind_if_revision_cancelled();
        let view = crate::references::declaring_view(db, class).unwrap_or(view);
        for (around, body) in surroundings(db, class) {
            if let Some(body) = body
                && seen.insert(body)
                && local_changes(db, body, around, new_name, |view, class| {
                    has(view, class, owner)
                })
            {
                return Some(new_name.into());
            }
            hidden.push(around);
            hidden.extend(all_supertypes(db, view, around));
        }
    }
    let mut seen = FxHashSet::default();
    hidden
        .into_iter()
        .filter(|class| *class != owner && seen.insert(*class))
        .filter_map(|class| Some((class, value(db, view, class, new_name)?)))
        .any(|(class, value)| {
            any_use_changes(db, &uses_of(db, &value), |view, through| {
                // Below the renamed field, the hidden one is the nearer.
                let has_hidden = has(view, through, class);
                let keeps = has_hidden && below.contains(&class);
                Through::field(!keeps && has(view, through, owner), has_hidden)
            })
        })
        .then(|| new_name.into())
}

/// What the class a use goes through tells about its meaning.
#[derive(Clone, Copy)]
enum Through {
    /// The use names another variable there.
    Changes,
    /// The class has the variable the use names.
    Keeps,
    /// The class has neither, and the next one around it decides.
    Passes,
}

impl Through {
    fn field(changes: bool, has: bool) -> Self {
        match (changes, has) {
            (true, _) => Through::Changes,
            (false, true) => Through::Keeps,
            (false, false) => Through::Passes,
        }
    }
}

/// The classes around `class`, innermost first, each with the body in it that
/// declares the class before it, if one does.
pub fn surroundings<'db>(
    db: &'db dyn Db,
    class: TypeId<'db>,
) -> Vec<(TypeId<'db>, Option<FunctionLoc<'db>>)> {
    let mut found = Vec::new();
    let mut inner = class;
    loop {
        let (around, body) = match vlie_hir_queries::declaring_body(db, inner) {
            Some((func, index)) => match class_with_member(db, inner, func, index) {
                Some(class) => (Some(class), None),
                None => {
                    let class = vlie_hir_queries::inner_class_type_id(db, func).or_else(|| {
                        vlie_name_resolution::enclosing_type_ids(db, func)
                            .first()
                            .copied()
                    });
                    (class, Some(func))
                }
            },
            None => (
                vlie_declaration_index::enclosing_class_type_id(db, inner),
                None,
            ),
        };
        let Some(around) = around else {
            return found;
        };
        found.push((around, body));
        inner = around;
    }
}

/// The class of the body of `func` that `class`, its local class `index`, is
/// a member of.
fn class_with_member<'db>(
    db: &'db dyn Db,
    class: TypeId<'db>,
    func: FunctionLoc<'db>,
    index: u32,
) -> Option<TypeId<'db>> {
    if !matches!(class.origin(db), DeclOrigin::Local { .. }) {
        return None;
    }
    let lowered = vlie_hir_queries::function_body(db, func);
    let local = lowered.body.local_classes.get(index as usize)?;
    match (local.parent_local_index, local.parent_anonymous_index) {
        (Some(parent), _) => vlie_hir_queries::local_class_type_id(db, &lowered.body, func, parent),
        (None, Some(parent)) => Some(vlie_hir_queries::anonymous_class_type_id(db, func, parent)),
        (None, None) => None,
    }
}

/// Whether a use of a Java local `name` of `body`, a body of the class
/// `around`, is in a class that `takes` accepts, whose field hides the local.
/// Kotlin prefers a local to every receiver.
pub fn local_changes<'db>(
    db: &'db VlieDatabase,
    body: FunctionLoc<'db>,
    around: TypeId<'db>,
    name: &str,
    takes: impl Fn(ClassViewKey<'db>, TypeId<'db>) -> bool,
) -> bool {
    let java = db
        .lookup_file(body.file(db))
        .is_some_and(|file| file.language(db) == Language::Java);
    if !java {
        return false;
    }
    let lowered = vlie_hir_queries::function_body(db, body);
    lowered
        .body
        .bindings
        .iter()
        .filter(|(_, binding)| binding.name == name)
        .any(|(binding, _)| {
            let local = DefKind::Local {
                body_owner: body,
                binding,
            };
            any_use_changes(db, &uses_of(db, &local), |view, class| {
                if class == around {
                    Through::Keeps
                } else {
                    Through::field(takes(view, class), false)
                }
            })
        })
}

/// Where `symbol` is used.
fn uses_of(db: &VlieDatabase, symbol: &DefKind<'_>) -> Vec<(FileId, TextRange)> {
    find_references(db, symbol, false)
        .into_iter()
        .map(|r| (r.file, r.range))
        .collect()
}

/// The field or property `name` that `class` declares.
fn value<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    class: TypeId<'db>,
    name: &str,
) -> Option<DefKind<'db>> {
    if let Some(items) = vlie_hir_queries::local_or_anon_members(db, class) {
        (0..).zip(items.iter()).find_map(|(index, item)| {
            let member = MemberId::new(class, index);
            match item {
                MemberItem::Field(f) if f.name.as_str() == name => Some(DefKind::Field(member)),
                MemberItem::Property(p) if p.name.as_str() == name => {
                    Some(DefKind::Property(member))
                }
                _ => None,
            }
        })
    } else {
        type_decl(db, view, class)
            .members_by_name(db, &vlie_item_tree::Name::new(name))
            .iter()
            .map(|member| crate::symbol::member_symbol(class, member))
            .find(|symbol| matches!(symbol, DefKind::Field(_) | DefKind::Property(_)))
    }
}

/// Whether one of `uses` changes its meaning, as `through` judges the classes
/// it goes through, in the view of the file that holds the use.
fn any_use_changes<'db>(
    db: &'db VlieDatabase,
    uses: &[(FileId, TextRange)],
    through: impl Fn(ClassViewKey<'db>, TypeId<'db>) -> Through,
) -> bool {
    let mut by_file: FxHashMap<FileId, Vec<TextRange>> = FxHashMap::default();
    for &(file, range) in uses {
        by_file.entry(file).or_default().push(range);
    }
    by_file.into_iter().any(|(file, ranges)| {
        let Some(source) = db.lookup_file(file) else {
            return false;
        };
        let view = symbol_view(db, source);
        let mut classes = UseClasses::new(db, source);
        // Most uses go through a few classes.
        let mut judged: FxHashMap<TypeId<'db>, Through> = FxHashMap::default();
        ranges.into_iter().any(|range| {
            db.unwind_if_revision_cancelled();
            for class in classes.of_use(range) {
                match *judged.entry(class).or_insert_with(|| through(view, class)) {
                    Through::Changes => return true,
                    Through::Keeps => return false,
                    Through::Passes => {}
                }
            }
            false
        })
    })
}

/// The classes that the uses of fields in one file go through.
struct UseClasses<'db> {
    db: &'db VlieDatabase,
    file: SourceFile,
    root: SyntaxNode,
    /// What each body selects a name from, by the end of the selection.
    receivers: FxHashMap<FunctionLoc<'db>, FxHashMap<TextSize, ExprId<'db>>>,
    /// The classes whose static members imports on demand supply. An import
    /// of one name is a qualified use of what it names.
    imported: Vec<TypeId<'db>>,
}

impl<'db> UseClasses<'db> {
    fn new(db: &'db VlieDatabase, file: SourceFile) -> Self {
        let root = vlie_parse_queries::queries::full_cst(db, file).cst();
        let imported = root
            .descendants()
            .filter(|import| {
                let has = |kind| import.children_with_tokens().any(|el| el.kind() == kind);
                match import.kind() {
                    SyntaxKind::IMPORT_DECL => has(SyntaxKind::STATIC_KW) && has(SyntaxKind::STAR),
                    SyntaxKind::KT_IMPORT_DIRECTIVE => has(SyntaxKind::STAR),
                    _ => false,
                }
            })
            .filter_map(|import| {
                let segments = crate::navigation::name_segments(&import);
                crate::navigation::resolve_segments(db, file, &segments, &[])
            })
            .collect();
        Self {
            db,
            file,
            root,
            receivers: FxHashMap::default(),
            imported,
        }
    }

    /// The classes that the name at `range` is looked up in, nearest first.
    fn of_use(&mut self, range: TextRange) -> Vec<TypeId<'db>> {
        let token = crate::navigation::identifier_at(&self.root, range.start());
        if let Some(token) = token.filter(|token| !is_simple_name(token)) {
            return self.before_dot(&token);
        }
        let Self { db, file, .. } = *self;
        let mut classes = Vec::new();
        // A Kotlin lambda or extension gives its body a receiver of its own.
        if file.language(db).is_kotlin()
            && let Some(cursor) =
                cursor_scope(db, file, &self.root, TextRange::empty(range.start()))
        {
            let inferred = vlie_inference_bodies::inference(db, cursor.func);
            classes.extend(
                vlie_inference_bodies::implicit_receivers_at(
                    db,
                    cursor.func,
                    cursor.scope,
                    &inferred,
                )
                .into_iter()
                .filter_map(|ty| class_of(db, ty)),
            );
        }
        let node = self.root.covering_element(range);
        if let Some(node) = node.as_node().cloned().or_else(|| node.parent()) {
            // A class of a body can be around another one without a body of
            // its own between them.
            for class in bodies_around(db, file, &node)
                .into_iter()
                .filter_map(|func| vlie_hir_queries::inner_class_type_id(db, func))
            {
                classes.push(class);
                classes.extend(
                    surroundings(db, class)
                        .into_iter()
                        .map(|(around, _)| around),
                );
            }
        }
        classes.extend(crate::access::Access::at(db, file, &self.root, range.end()).classes);
        classes.extend(&self.imported);
        classes
    }

    /// The classes of what stands before the dot of the qualified name `token`:
    /// several for a type variable or an intersection.
    fn before_dot(&mut self, token: &SyntaxToken) -> Vec<TypeId<'db>> {
        let Self { db, file, .. } = *self;
        let end = token.text_range().end();
        let bodies = token
            .parent()
            .map_or_else(Vec::new, |node| bodies_around(db, file, &node));
        for func in bodies {
            let receivers = self
                .receivers
                .entry(func)
                .or_insert_with(|| receivers(db, func));
            if let Some(&receiver) = receivers.get(&end) {
                let inferred = vlie_inference_bodies::inference(db, func);
                if let Some(class) = inferred.named_type(receiver) {
                    return vec![class];
                }
                let ty = inferred.expr_types.get(receiver);
                let view = symbol_view(db, file);
                return ty.map_or_else(Vec::new, |ty| member_classes(db, view, ty));
            }
        }
        // Outside bodies, only a class qualifies a field.
        std::iter::successors(token.prev_token(), SyntaxToken::prev_token)
            .find(|t| !t.kind().is_trivia() && t.kind() != SyntaxKind::DOT)
            .filter(|t| t.kind() == SyntaxKind::IDENT)
            .and_then(|class| symbol_at(db, file, class.text_range().start()))
            .and_then(|symbol| match symbol {
                DefKind::Type(class) => Some(class),
                _ => None,
            })
            .into_iter()
            .collect()
    }
}

/// What the body of `func` selects each name from, by the end of the
/// selection, which is that of the name.
fn receivers<'db>(db: &'db dyn Db, func: FunctionLoc<'db>) -> FxHashMap<TextSize, ExprId<'db>> {
    let body = vlie_hir_queries::function_body(db, func);
    let base = vlie_hir_queries::body_base_offset(db, func);
    body.source_map
        .expr_sources()
        .filter_map(|(ptr, &expr)| match body.body.exprs[expr] {
            Expr::FieldAccess { receiver, .. } => Some((ptr.file_range(base).end(), receiver)),
            _ => None,
        })
        .collect()
}
