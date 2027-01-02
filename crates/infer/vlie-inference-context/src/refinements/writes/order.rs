// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which writes of a body can follow the creation of a closure.
//!
//! kotlinc's `FirLocalVariableAssignmentAnalyzer` decides this from the
//! structure of the body before it resolves it. Of two places, the later one
//! follows the earlier one unless they are in different branches of one
//! expression. A loop repeats its body, so any two places in it follow each
//! other, except for a local the body declares, which each iteration declares
//! anew. A jump ends no path (`capturedWithControlJumps.kt` of kotlinc's
//! diagnostic tests).

use rowan::TextSize;
use rustc_hash::FxHashMap;
use vlie_hir_queries::{
    BodyWithSourceMap, Expr, ExprId, HirNode, InnerClass, ScopeIdx, each_child, each_pat_expr,
};

use super::{Position, creation_of};

/// An index into [`Order::regions`]. The body itself is the first region.
type RegionId = usize;

/// A part of a body in which every place has the same branches and loops
/// around it.
struct Region<'db> {
    /// The region around this one. The body is its own.
    parent: RegionId,
    part: Part<'db>,
}

enum Part<'db> {
    Body,
    Loop(ExprId<'db>),
    /// One of the branches of an expression.
    Branch(ExprId<'db>),
}

/// A place in a body: where a closure is created or a write performed.
#[derive(Clone)]
pub(super) struct Place {
    region: RegionId,
    at: Position,
}

/// The branches and loops of a body.
pub(super) struct Order<'a, 'db> {
    bwsm: &'a BodyWithSourceMap<'db>,
    regions: Vec<Region<'db>>,
    /// The region of each expression.
    exprs: FxHashMap<ExprId<'db>, RegionId>,
    /// The region of each local class, by its index.
    classes: FxHashMap<u32, RegionId>,
}

/// The regions around a place, each with the one inside it that holds the
/// place, unless it is the nearest.
pub(super) type Around = FxHashMap<RegionId, Option<RegionId>>;

impl<'a, 'db> Order<'a, 'db> {
    pub(super) fn of(bwsm: &'a BodyWithSourceMap<'db>) -> Self {
        let mut order = Self {
            bwsm,
            regions: vec![Region {
                parent: 0,
                part: Part::Body,
            }],
            exprs: FxHashMap::default(),
            classes: FxHashMap::default(),
        };
        let body = &bwsm.body;
        let mut pending: Vec<_> = body.roots().map(|root| (HirNode::Expr(root), 0)).collect();
        pending.reverse();
        let mut children = Vec::new();
        while let Some((node, region)) = pending.pop() {
            order.enter(node, region, &mut children);
            pending.extend(children.drain(..).rev());
        }
        order
    }

    /// Record `node`, which is in `region`, and collect its children, each
    /// with the region it is in.
    fn enter(
        &mut self,
        node: HirNode<'db>,
        region: RegionId,
        children: &mut Vec<(HirNode<'db>, RegionId)>,
    ) {
        let bwsm = self.bwsm;
        let body = &bwsm.body;
        let HirNode::Expr(id) = node else {
            each_child(body, node, |child| children.push((child, region)));
            return;
        };
        self.exprs.insert(id, region);
        let mut push = |expr, region| children.push((HirNode::Expr(expr), region));
        match &body.exprs[id] {
            Expr::If {
                condition,
                then_branch,
                else_branch,
            } => {
                let first = self.open(region, Part::Branch(id));
                push(*condition, first);
                push(*then_branch, first);
                if let Some(other) = else_branch {
                    push(*other, self.open(region, Part::Branch(id)));
                }
            }
            Expr::Match {
                scrutinee, arms, ..
            } => {
                push(*scrutinee, region);
                for arm in arms {
                    let branch = self.open(region, Part::Branch(id));
                    each_pat_expr(body, arm.pat, |operand| push(operand, branch));
                    if let Some(guard) = arm.guard {
                        push(guard, branch);
                    }
                    push(arm.body, branch);
                }
            }
            Expr::Try {
                body: tried,
                catches,
                finally,
                ..
            } => {
                push(*tried, region);
                for catch in catches {
                    push(catch.body, self.open(region, Part::Branch(id)));
                }
                if let Some(finally) = finally {
                    push(*finally, region);
                }
            }
            Expr::Loop { .. } => {
                let inside = self.open(region, Part::Loop(id));
                each_child(body, node, |child| children.push((child, inside)));
            }
            Expr::Block { .. } => {
                self.declare_classes(id, region);
                each_child(body, node, |child| children.push((child, region)));
            }
            _ => each_child(body, node, |child| children.push((child, region))),
        }
    }

    fn open(&mut self, parent: RegionId, part: Part<'db>) -> RegionId {
        self.regions.push(Region { parent, part });
        self.regions.len() - 1
    }

    /// Place the local classes written in `block`, unless a block inside it
    /// holds them, which the walk reaches later.
    fn declare_classes(&mut self, block: ExprId<'db>, region: RegionId) {
        let range = self.bwsm.source_map.block_scope_range_in_body(block);
        for (index, class) in (0..).zip(&self.bwsm.body.local_classes) {
            if class.declaration_site.is_within_range_in_body(range) {
                self.classes.insert(index, region);
            }
        }
    }

    /// The place of `expr`, which ends or starts at the position `at`.
    pub(super) fn expr(&self, expr: ExprId<'db>, at: Position) -> Place {
        Place {
            region: self.exprs.get(&expr).copied().unwrap_or_default(),
            at,
        }
    }

    /// The place of the declaration or creation of `class`.
    pub(super) fn class(&self, class: InnerClass, at: Position) -> Place {
        let region = match class {
            InnerClass::Anonymous(index) => {
                creation_of(self.bwsm, index).and_then(|created| self.exprs.get(&created))
            }
            InnerClass::Local(index) => self.classes.get(&index),
        };
        Place {
            region: region.copied().unwrap_or_default(),
            at,
        }
    }

    fn around(&self, place: &Place) -> Around {
        let mut around = Around::default();
        around.insert(place.region, None);
        let mut inside = place.region;
        while !matches!(self.regions[inside].part, Part::Body) {
            let region = self.regions[inside].parent;
            around.insert(region, Some(inside));
            inside = region;
        }
        around
    }

    /// The places that can follow `first`.
    pub(super) fn after(&self, first: &Place) -> After<'_, 'a, 'db> {
        After {
            order: self,
            at: first.at.clone(),
            around: self.around(first),
        }
    }
}

/// The places that can follow one.
pub(super) struct After<'o, 'a, 'db> {
    order: &'o Order<'a, 'db>,
    at: Position,
    around: Around,
}

impl<'db> After<'_, '_, 'db> {
    /// Whether a write at `place` of a local that `declared_in` declares can
    /// follow.
    pub(super) fn reaches(&self, place: &Place, declared_in: ScopeIdx<'db>) -> bool {
        let regions = &self.order.regions;
        let mut inside = None;
        let mut common = place.region;
        let first_inside = loop {
            if let Some(&first_inside) = self.around.get(&common) {
                break first_inside;
            }
            inside = Some(common);
            common = regions[common].parent;
        };
        self.repeats(common, declared_in)
            || (self.at < place.at && !self.excludes(first_inside, inside))
    }

    /// Whether the nearest loop that holds `region` and everything in it
    /// repeats with the same local.
    fn repeats(&self, mut region: RegionId, declared_in: ScopeIdx<'db>) -> bool {
        let Order { bwsm, regions, .. } = self.order;
        loop {
            match regions[region].part {
                Part::Body => return false,
                Part::Loop(id) => {
                    return bwsm.scopes.encloses(declared_in, bwsm.scopes.scope_of(id));
                }
                Part::Branch(_) => region = regions[region].parent,
            }
        }
    }

    /// Whether two regions next to each other are branches of one expression.
    fn excludes(&self, first: Option<RegionId>, second: Option<RegionId>) -> bool {
        let branch = |region: Option<RegionId>| match self.order.regions[region?].part {
            Part::Branch(id) => Some(id),
            Part::Body | Part::Loop(_) => None,
        };
        branch(first).is_some_and(|id| branch(second) == Some(id))
    }
}

/// The offset of the last character before `end`, or `end` at the start of a
/// body.
pub(super) fn last_before(end: TextSize) -> TextSize {
    end.checked_sub(TextSize::from(1)).unwrap_or(end)
}
