// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Salsa-interned body address ([`FunctionLoc`]) and owner/step re-exports.

use vlie_core::FileId;
use vlie_declaration_types::ItemLoc;

pub use vlie_salsa::{Annotated, BodyOwner, InnerClass, InnerMember, InnerStep};

/// The address of a body: the file, the class or top-level function the
/// body is in, what within it the body belongs to, and the path through the
/// classes declared inside bodies to the body itself. Two bodies with the
/// same address intern to one `FunctionLoc`.
///
/// An annotation body's owner, [`BodyOwner::Annotations`], or a script's
/// executable statement body, [`BodyOwner::Script`], may stand in
/// the file's own scope: a [`BodyOwner::Member`],
/// [`BodyOwner::DefaultConstructor`] or [`BodyOwner::ClassInit`] owner needs
/// a class or function, so its `item_loc` is `Some`.
/// [`FunctionLoc::of_member`], [`FunctionLoc::class_init`] and
/// [`FunctionLoc::annotations`] build only valid addresses; a caller of
/// `FunctionLoc::new` keeps the rule itself, and lowering yields the empty
/// body for an address that breaks it.
///
/// The address is injective: `function_body` lowers exactly one body
/// for each, so a [`crate::ScopeIdx`] minted by `function_body(db, func)`
/// always indexes that body's scope tree.
#[salsa::interned(debug)]
pub struct FunctionLoc {
    #[returns(clone)]
    pub file: FileId,
    /// The class whose member the body is, or the top-level function it is;
    /// `None` for the file's own scope, which names no class and holds
    /// annotation bodies or executable script statements. `as_ref`
    /// avoids cloning the heap-allocated nesting inside `ItemLoc` on every
    /// getter call.
    #[returns(as_ref)]
    pub item_loc: Option<ItemLoc>,
    /// What within [`FunctionLoc::item_loc`] the body belongs to.
    #[returns(copy)]
    pub owner: BodyOwner,
    /// The path from the item-tree member's body to this body, `None` for
    /// the member's own and never empty otherwise. Each [`InnerStep`] names a
    /// class the previous body declares, an anonymous class or object literal
    /// or a local class, by its index in `Body.anonymous_classes` or
    /// `Body.local_classes`, and the member of it whose body is the next: a
    /// method or constructor, a field's initializer or an initializer block.
    /// [`FunctionLoc::child`] builds a path.
    #[returns(ref)]
    pub inner_path: Option<Box<[InnerStep]>>,
}

impl<'db> FunctionLoc<'db> {
    /// Trace execution for this body using its immutable address and its file's
    /// observational path, without forcing any declaration or body query.
    #[inline]
    pub fn stage_span(
        self,
        db: &'db dyn vlie_salsa::Db,
        stage: &'static str,
        query: &'static str,
    ) -> Option<vlie_runtime::stage_spans::StageSpan<'db>> {
        vlie_runtime::stage_spans::stage_span(stage, query, || {
            let file = db.lookup_file(self.file(db));
            let path = file.map_or("<missing>", |file| file.trace_path(db));
            let function = format!(
                "{:?}/{:?}/{:?}",
                self.item_loc(db),
                self.owner(db),
                self.inner_path(db)
            );
            (path, Some(function))
        })
    }

    /// [`FunctionLoc::inner_path`] as a slice, empty for a member of a class
    /// the item tree declares.
    pub fn inner(self, db: &'db dyn vlie_salsa::Db) -> &'db [InnerStep] {
        self.inner_path(db).as_deref().unwrap_or_default()
    }

    /// The last step of [`FunctionLoc::inner`]: the class declared inside a
    /// body that this body is a member of, and which member. `None` for a
    /// member of a class the item tree declares.
    pub fn inner_step(self, db: &'db dyn vlie_salsa::Db) -> Option<InnerStep> {
        self.inner(db).last().copied()
    }

    /// The body that declares the class this body is a member of: `self`
    /// without its last step, or `self` for a member of a class the item
    /// tree declares.
    pub fn parent(self, db: &'db dyn vlie_salsa::Db) -> FunctionLoc<'db> {
        let inner = self.inner(db);
        let Some((_, outer)) = inner.split_last() else {
            return self;
        };
        FunctionLoc::new(
            db,
            self.file(db),
            self.item_loc(db).cloned(),
            self.owner(db),
            (!outer.is_empty()).then(|| outer.into()),
        )
    }

    /// The same body as the file that declares it addresses it: `self` in
    /// [`vlie_salsa::declaring_file`], so the views of one common file agree.
    pub fn declared(self, db: &'db dyn vlie_salsa::Db) -> FunctionLoc<'db> {
        let file = self.file(db);
        let declaring = vlie_salsa::declaring_file(db, file);
        if declaring == file {
            return self;
        }
        FunctionLoc::new(
            db,
            declaring,
            self.item_loc(db).cloned(),
            self.owner(db),
            self.inner_path(db).clone(),
        )
    }

    /// The body of member `index` of the class `item_loc` names, or of the
    /// top-level function it names when `index` is 0.
    pub fn of_member(
        db: &'db dyn vlie_salsa::Db,
        file: FileId,
        item_loc: ItemLoc,
        index: u32,
    ) -> FunctionLoc<'db> {
        FunctionLoc::new(db, file, Some(item_loc), BodyOwner::Member(index), None)
    }

    /// The executable statements of a Kotlin script in its own file scope.
    pub fn script(db: &'db dyn vlie_salsa::Db, file: FileId) -> FunctionLoc<'db> {
        FunctionLoc::new(db, file, None, BodyOwner::Script, None)
    }

    /// The initialization body of the Kotlin class `item_loc` names: its
    /// property initializers, property delegates and `init` blocks, which
    /// `function_body` lowers as one block with the primary
    /// constructor's parameters as parameters.
    pub fn class_init(
        db: &'db dyn vlie_salsa::Db,
        file: FileId,
        item_loc: ItemLoc,
    ) -> FunctionLoc<'db> {
        FunctionLoc::new(db, file, Some(item_loc), BodyOwner::ClassInit, None)
    }

    /// The body of the getter or, when `setter`, of the setter of the
    /// Kotlin property at `property` of the class `item_loc` names, or of the
    /// top-level property it names when `property` is 0.
    pub fn accessor(
        db: &'db dyn vlie_salsa::Db,
        file: FileId,
        item_loc: ItemLoc,
        property: u32,
        setter: bool,
    ) -> FunctionLoc<'db> {
        FunctionLoc::new(
            db,
            file,
            Some(item_loc),
            BodyOwner::Accessor { property, setter },
            None,
        )
    }

    /// The Kotlin property whose value or accessor this body is, in `tree`,
    /// the item tree of the body's file; `None` for any other body.
    pub fn property_item<'t>(
        self,
        db: &'db dyn vlie_salsa::Db,
        tree: &'t vlie_item_tree::ItemTree,
    ) -> Option<&'t vlie_item_tree::PropertyItem> {
        if self.inner_path(db).is_some() {
            return None;
        }
        let member = self.member(db)?;
        let loc = self.item_loc(db)?;
        if loc.nesting.is_empty()
            && let Some(vlie_item_tree::Item::Property(property)) =
                tree.items.get(loc.top_level as usize)
        {
            return (member == 0).then_some(property);
        }
        match self.class_member(db, tree)? {
            vlie_item_tree::MemberItem::Property(property) => Some(property),
            _ => None,
        }
    }

    /// The index of the member whose body or accessor, or whose inner
    /// class's body, this is; `None` for a default constructor's, a class
    /// initialization or an annotation body.
    pub fn member(self, db: &'db dyn vlie_salsa::Db) -> Option<u32> {
        match self.owner(db) {
            BodyOwner::Member(index) => Some(index),
            BodyOwner::Accessor { property, .. } => Some(property),
            BodyOwner::Script
            | BodyOwner::DefaultConstructor
            | BodyOwner::ClassInit
            | BodyOwner::Annotations(_) => None,
        }
    }

    /// The member [`FunctionLoc::member`] names in `tree`, the item tree of
    /// the body's file; `None` for a body of no member.
    pub fn class_member<'t>(
        self,
        db: &'db dyn vlie_salsa::Db,
        tree: &'t vlie_item_tree::ItemTree,
    ) -> Option<&'t vlie_item_tree::MemberItem> {
        vlie_declaration_index::class_member(tree, self.item_loc(db)?, self.member(db)?)
    }

    /// The method [`FunctionLoc::member`] names in `tree`, the item tree of
    /// the body's file, or the top-level function the body is; `None` for a
    /// body of no method.
    pub fn function_item<'t>(
        self,
        db: &'db dyn vlie_salsa::Db,
        tree: &'t vlie_item_tree::ItemTree,
    ) -> Option<&'t vlie_item_tree::FunctionItem> {
        let BodyOwner::Member(index) = self.owner(db) else {
            return None;
        };
        vlie_declaration_index::function_item(tree, self.item_loc(db)?, index)
    }

    /// The declaration of the function whose body this is: the item tree's
    /// for a top-level function or a member method, read from `tree`, the
    /// item tree of the body's file, and the method's own for a member of a
    /// class declared inside a body. `None` for a body of no function.
    pub fn declaration<'t>(
        self,
        db: &'db dyn vlie_salsa::Db,
        tree: &'t vlie_item_tree::ItemTree,
    ) -> Option<std::borrow::Cow<'t, vlie_item_tree::FunctionItem>> {
        if self.inner_step(db).is_some() {
            static RESOLVER: std::sync::OnceLock<Option<&'static InnerMethodResolver>> =
                std::sync::OnceLock::new();
            return (*RESOLVER
                .get_or_init(|| inventory::iter::<InnerMethodResolver>.into_iter().next()))
            .and_then(|resolver| (resolver.anonymous_method_item)(db, self))
            .map(std::borrow::Cow::Owned);
        }
        self.function_item(db, tree).map(std::borrow::Cow::Borrowed)
    }

    /// The class declared inside a body that this body is a member of.
    pub fn inner_class(self, db: &'db dyn vlie_salsa::Db) -> Option<InnerClass> {
        self.inner_step(db).map(|step| step.class)
    }

    /// The position among its class's methods of the method this body is,
    /// when it is one of a class declared inside a body.
    pub fn inner_method_index(self, db: &'db dyn vlie_salsa::Db) -> Option<u32> {
        match self.inner_step(db)?.member {
            InnerMember::Method(index) => Some(index),
            InnerMember::Field(_)
            | InnerMember::Initializer(_)
            | InnerMember::DefaultConstructor
            | InnerMember::ClassInit
            | InnerMember::Property(_)
            | InnerMember::Accessor { .. }
            | InnerMember::Annotations => None,
        }
    }

    /// The body of annotation element values that `annotated`, in the class
    /// `scope` names, writes, or in the file's own scope when `scope` is
    /// `None`.
    pub fn annotations(
        db: &'db dyn vlie_salsa::Db,
        file: FileId,
        scope: Option<ItemLoc>,
        annotated: Annotated,
    ) -> FunctionLoc<'db> {
        FunctionLoc::new(db, file, scope, BodyOwner::Annotations(annotated), None)
    }

    /// What this body holds the annotation element values of, or `None`
    /// when it is no annotation body.
    pub fn annotated(self, db: &'db dyn vlie_salsa::Db) -> Option<Annotated> {
        if self.inner_path(db).is_some() {
            return None;
        }
        match self.owner(db) {
            BodyOwner::Annotations(annotated) => Some(annotated),
            BodyOwner::Member(_)
            | BodyOwner::Script
            | BodyOwner::DefaultConstructor
            | BodyOwner::ClassInit
            | BodyOwner::Accessor { .. } => None,
        }
    }

    /// Whether the body's scope is its file's own, which names no class.
    pub fn in_file_scope(self, db: &'db dyn vlie_salsa::Db) -> bool {
        self.item_loc(db).is_none()
    }

    /// The body `self` extended by `step`: a member of a class this body
    /// declares.
    pub fn child(self, db: &'db dyn vlie_salsa::Db, step: InnerStep) -> FunctionLoc<'db> {
        let mut inner = self.inner(db).to_vec();
        inner.push(step);
        FunctionLoc::new(
            db,
            self.file(db),
            self.item_loc(db).cloned(),
            self.owner(db),
            Some(inner.into_boxed_slice()),
        )
    }
}

/// Port submitted by `vlie-hir-queries` so [`FunctionLoc::declaration`] resolves
/// methods of classes declared inside bodies without a crate cycle.
pub struct InnerMethodResolver {
    /// Extracts the [`vlie_item_tree::FunctionItem`] for an inner-class method body.
    pub anonymous_method_item: for<'db> fn(
        &'db dyn vlie_salsa::Db,
        FunctionLoc<'db>,
    ) -> Option<vlie_item_tree::FunctionItem>,
}

inventory::collect!(InnerMethodResolver);
