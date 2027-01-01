// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A syntax node or token as a script reads it.
//!
//! A `rowan` node is neither `Send` nor allowed to outlive the run, so the
//! value holds the way to the node from its file's root and walks it again
//! on each read (REQ-0783).

use crate::api::{Type, field, record};
use std::sync::Arc;

use allocative::Allocative;
use rowan::{NodeOrToken, TextRange, TextSize};
use starlark::any::ProvidesStaticType;
use starlark::starlark_simple_value;
use starlark::values::list::AllocList;
use starlark::values::structs::AllocStruct;
use starlark::values::{Heap, NoSerialize, StarlarkValue, Value, ValueLike, starlark_value};
use vlie_core::FileId;
use vlie_parse_queries::{SyntaxNode, SyntaxToken};
use vlie_salsa::{SourceFile, VlieDatabase};
use vlie_syntax_kind::SyntaxKind;

use crate::place::Place;
use crate::run::{Run, Stop, stopped};

const STALE_NODE: &str = "stale node handle: re-query after staging edits";

type Element = NodeOrToken<SyntaxNode, SyntaxToken>;

/// One node or token of one run.
#[derive(Debug, ProvidesStaticType, NoSerialize, Allocative)]
pub(crate) struct NodeValue {
    #[allocative(skip)]
    pub(crate) run: Arc<Run>,
    #[allocative(skip)]
    file: FileId,
    /// Staging version of the snapshot that issued this handle (`0` for base).
    snapshot_version: u64,
    /// The index of each child to descend to from the root.
    #[allocative(skip)]
    way: Box<[u32]>,
    #[allocative(skip)]
    kind: SyntaxKind,
    #[allocative(skip)]
    range: TextRange,
    is_token: bool,
}
starlark_simple_value!(NodeValue);

const ATTRIBUTES: &[&str] = &[
    "kind",
    "text",
    "text_range",
    "location",
    "is_token",
    "parent",
    "children",
];

impl std::fmt::Display for NodeValue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "<node {:?}>", self.kind)
    }
}

fn root(db: &VlieDatabase, file: SourceFile) -> SyntaxNode {
    SyntaxNode::new_root(
        vlie_parse_queries::queries::full_cst(db, file)
            .green()
            .clone(),
    )
}

impl NodeValue {
    fn new(
        run: &Arc<Run>,
        file: FileId,
        snapshot_version: u64,
        way: Box<[u32]>,
        element: &Element,
    ) -> NodeValue {
        NodeValue {
            run: Arc::clone(run),
            file,
            snapshot_version,
            way,
            kind: element.kind(),
            range: element.text_range(),
            is_token: element.as_token().is_some(),
        }
    }

    fn ensure_fresh_attr(&self) -> starlark::Result<()> {
        if self.snapshot_version != self.run.handle_version() {
            self.run.stop(Stop::Raised(STALE_NODE.to_owned()));
            return Err(stopped());
        }
        Ok(())
    }

    /// The innermost node of `file` that holds `offset`: the parent of the
    /// token that starts there, or of the one around it.
    pub(crate) fn at(
        run: &Arc<Run>,
        db: &VlieDatabase,
        file: SourceFile,
        offset: TextSize,
    ) -> Option<NodeValue> {
        let node = vlie_parse_queries::positioning::token_at_offset(&root(db, file), offset)
            .right_biased()?
            .parent()?;
        let mut way: Vec<u32> = node
            .ancestors()
            .filter(|ancestor| ancestor.parent().is_some())
            .map(|ancestor| u32::try_from(ancestor.index()).unwrap_or(u32::MAX))
            .collect();
        way.reverse();
        let element = NodeOrToken::Node(node);
        Some(NodeValue::new(
            run,
            file.file_id(db),
            run.handle_version(),
            way.into(),
            &element,
        ))
    }

    fn element(&self, db: &VlieDatabase) -> Option<Element> {
        let file = db.lookup_file(self.file)?;
        let mut element = NodeOrToken::Node(root(db, file));
        for &index in &self.way {
            element = element
                .as_node()?
                .children_with_tokens()
                .nth(index as usize)?;
        }
        Some(element)
    }

    fn attribute<'v>(&self, name: &str, heap: Heap<'v>) -> starlark::Result<Option<Value<'v>>> {
        self.ensure_fresh_attr()?;
        let run = &self.run;
        let node = |way: Box<[u32]>, element: &Element| {
            heap.alloc(NodeValue::new(
                run,
                self.file,
                self.snapshot_version,
                way,
                element,
            ))
        };
        Ok(Some(match name {
            "kind" => heap.alloc(format!("{:?}", self.kind)),
            "is_token" => Value::new_bool(self.is_token),
            "text_range" => heap.alloc(AllocStruct([
                ("start", heap.alloc(u32::from(self.range.start()))),
                ("end", heap.alloc(u32::from(self.range.end()))),
            ])),
            "text" => {
                run.charge("node.text")?;
                let text = run.read(|db| {
                    let file = db.lookup_file(self.file)?;
                    let range = std::ops::Range::<usize>::from(self.range);
                    Some(heap.alloc(file.content(db).get(range)?))
                })?;
                text.unwrap_or_else(Value::new_none)
            }
            "location" => {
                run.charge("node.location")?;
                let place = run.read(|db| {
                    let file = db.lookup_file(self.file)?;
                    Some(Place::in_file(run, db, file, self.range))
                })?;
                place.map_or_else(Value::new_none, |place| place.alloc(heap))
            }
            "parent" => {
                run.charge("node.parent")?;
                let Some((_, way)) = self.way.split_last() else {
                    return Ok(Some(Value::new_none()));
                };
                let parent = run.read(|db| {
                    let parent = match self.element(db)? {
                        NodeOrToken::Node(node) => node.parent()?,
                        NodeOrToken::Token(token) => token.parent()?,
                    };
                    Some(node(way.into(), &NodeOrToken::Node(parent)))
                })?;
                parent.unwrap_or_else(Value::new_none)
            }
            "children" => {
                run.charge("node.children")?;
                let children: Vec<Value<'v>> = run.read(|db| {
                    let element = self.element(db);
                    let parent = element.as_ref().and_then(NodeOrToken::as_node);
                    parent
                        .into_iter()
                        .flat_map(SyntaxNode::children_with_tokens)
                        .zip(0..)
                        .map(|(child, index)| {
                            let way = self.way.iter().copied().chain([index]).collect();
                            node(way, &child)
                        })
                        .collect()
                })?;
                run.charge_items(children.len() as u64);
                heap.alloc(AllocList(children))
            }
            _ => return Ok(None),
        }))
    }
}

#[starlark_value(type = "node")]
impl<'v> StarlarkValue<'v> for NodeValue {
    fn get_attr(&self, name: &str, heap: Heap<'v>) -> Option<Value<'v>> {
        match self.attribute(name, heap) {
            Ok(value) => value,
            Err(error) => {
                if !self.run.is_stopped() {
                    self.run.stop(Stop::Raised(error.to_string()));
                }
                None
            }
        }
    }

    fn dir_attr(&self) -> Vec<String> {
        ATTRIBUTES.iter().map(|&name| name.to_owned()).collect()
    }

    fn equals(&self, other: Value<'v>) -> starlark::Result<bool> {
        Ok(other.downcast_ref::<NodeValue>().is_some_and(|other| {
            other.file == self.file
                && other.snapshot_version == self.snapshot_version
                && other.way == self.way
        }))
    }
}

/// The declaration of `Node`.
pub(crate) const NODE: Type = Type {
    name: "Node",
    doc: "A syntax node or token of one file.",
    example: "workspace.file(\"src/p/Shape.java\").node_at((8, 5))",
    base: None,
    fields: &[
        field("kind", "str", "The syntax kind."),
        field("text", "str", "Its text, with the space before it."),
        field("text_range", "TextRange", "Its byte range in the file."),
        field("location", "Location", "Where it is."),
        field("is_token", "bool", "Whether it is a token."),
        field("parent", "Node | None", "The node around it."),
        field("children", "list[Node]", "Its nodes and tokens, in order."),
    ],
    methods: &[],
};

/// The declaration of `TextRange`.
pub(crate) const TEXT_RANGE: Type = record(
    "TextRange",
    "A range of bytes.",
    "workspace.file(\"src/p/Shape.java\").node_at((8, 5)).text_range",
    &[
        field("start", "int", "The first byte."),
        field("end", "int", "The byte past the last."),
    ],
);
