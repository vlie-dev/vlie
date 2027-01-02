// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The definitions an inference result names for the members, locals and
//! types the walk resolved.

use std::sync::Arc;

use rustc_hash::FxHashMap;
use vlie_declaration_types::MemberDeclKind;
use vlie_hir_queries::{DefId, DefKind, ExprId, FunctionLoc, MemberId, SparseMap};
use vlie_item_tree::MemberItem;
use vlie_name_resolution::ResolvedName;
use vlie_salsa::{Db, FileId, TypeId};

/// The declaration of each owner a resolution names, read once per
/// inference.
pub type MemberKinds<'db> = FxHashMap<TypeId<'db>, Arc<vlie_declaration_index::TypeDecl>>;

/// The `DefId` of member `member_index` of `tid`, kinded by what the member
/// declares: a call to a constructor is a `Constructor`, and a Kotlin
/// property read as a field is a `Property`, so one symbol has one `DefId`
/// whichever expression reached it. A member the owner doesn't list keeps
/// the kind the expression implies.
pub fn member_def_id<'db>(
    db: &'db dyn Db,
    from: FileId,
    members: &mut MemberKinds<'db>,
    tid: TypeId<'db>,
    member_index: u32,
    implied: impl FnOnce(MemberId<'db>) -> DefKind<'db>,
) -> DefId<'db> {
    let id = MemberId::new(tid, member_index);
    if let Some(items) = vlie_hir_queries::local_or_anon_members(db, tid) {
        let kind = match items.get(member_index as usize) {
            Some(MemberItem::Method(_)) => DefKind::Function(id),
            Some(MemberItem::Constructor(_)) => DefKind::Constructor(id),
            Some(MemberItem::Property(_)) => DefKind::Property(id),
            Some(MemberItem::Field(_) | MemberItem::EnumConstant(_)) => DefKind::Field(id),
            _ => implied(id),
        };
        return DefId::new(kind);
    }
    let declared = members
        .entry(tid)
        .or_insert_with(|| vlie_declaration_index::type_decl_from(db, from, tid));
    let kind = match declared.member(db, member_index) {
        Some(m) => match m.kind {
            MemberDeclKind::Method { .. } => DefKind::Function(id),
            MemberDeclKind::Constructor { .. } => DefKind::Constructor(id),
            MemberDeclKind::Property { .. } => DefKind::Property(id),
            MemberDeclKind::Field { .. } | MemberDeclKind::EnumConstant => DefKind::Field(id),
        },
        None => implied(id),
    };
    DefId::new(kind)
}

/// A member as the walk names it: its owner, and its index in the owner.
pub(super) type Member<'db> = (TypeId<'db>, u32);

/// The definitions of what one body resolved, each owner's declaration read
/// once.
pub(super) struct Definitions<'db> {
    db: &'db dyn Db,
    body: FunctionLoc<'db>,
    file: FileId,
    pub(super) members: MemberKinds<'db>,
}

impl<'db> Definitions<'db> {
    pub(super) fn new(db: &'db dyn Db, body: FunctionLoc<'db>) -> Self {
        Self {
            db,
            body,
            file: body.file(db),
            members: MemberKinds::default(),
        }
    }

    /// The definition of `member`, of the kind `implied` when its owner
    /// doesn't list it.
    pub(super) fn member(
        &mut self,
        (owner, index): Member<'db>,
        implied: fn(MemberId<'db>) -> DefKind<'db>,
    ) -> DefId<'db> {
        member_def_id(self.db, self.file, &mut self.members, owner, index, implied)
    }

    /// The definition of the member each expression resolved to.
    pub(super) fn members_by_expr(
        &mut self,
        resolved: impl Iterator<Item = (ExprId<'db>, Member<'db>)>,
        implied: fn(MemberId<'db>) -> DefKind<'db>,
    ) -> SparseMap<ExprId<'db>, DefId<'db>> {
        SparseMap::from_entries(
            resolved
                .map(|(expr, member)| (expr, self.member(member, implied)))
                .collect(),
        )
    }

    /// What the bare name `name` stands for, `None` for one that names no
    /// declaration a result can hold.
    pub(super) fn named(&mut self, name: &ResolvedName<'db>) -> Option<DefId<'db>> {
        let local = |body_owner, binding| {
            DefId::new(DefKind::Local {
                body_owner,
                binding,
            })
        };
        match *name {
            ResolvedName::Local(binding) => Some(local(self.body, binding)),
            ResolvedName::Captured { owner, binding } => Some(local(owner, binding)),
            ResolvedName::Type(owner) => Some(DefId::new(DefKind::Type(owner))),
            _ => {
                let member = self.named_member(name)?;
                let implied = match name {
                    ResolvedName::TopLevelFn { .. } => DefKind::Function,
                    // A field or property of an enclosing class, or of an
                    // implicit extension receiver.
                    _ => DefKind::Field,
                };
                Some(self.member(member, implied))
            }
        }
    }

    /// The functions and constructors among `names`, each once.
    pub(super) fn candidates(&mut self, names: &[ResolvedName<'db>]) -> Box<[DefId<'db>]> {
        let mut definitions = Vec::new();
        for name in names {
            let Some(member) = self.named_member(name) else {
                continue;
            };
            let definition = self.member(member, DefKind::Function);
            if matches!(
                definition.kind,
                DefKind::Function(_) | DefKind::Constructor(_)
            ) && !definitions.contains(&definition)
            {
                definitions.push(definition);
            }
        }
        definitions.into_boxed_slice()
    }

    /// The member `name` is, in its owner's index space. A top-level function
    /// is a member of its file's facade class (SPC-0600).
    fn named_member(&self, name: &ResolvedName<'db>) -> Option<Member<'db>> {
        match *name {
            ResolvedName::Member {
                owner,
                member_index,
            }
            | ResolvedName::Extension {
                receiver: owner,
                member_index,
            } => Some((owner, member_index)),
            ResolvedName::TopLevelFn { file, item_index } => {
                let file = self.db.lookup_file(file)?;
                let facade = vlie_declaration_index::source_facade(self.db, file)?;
                Some((facade, item_index))
            }
            _ => None,
        }
    }
}
