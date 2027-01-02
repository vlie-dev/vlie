// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Bounded inspection of the binary before Wasmtime expands its components.

use std::collections::BTreeMap;

use wasmparser::{
    ComponentAlias, ComponentExternalKind, ComponentInstance, ComponentOuterAliasKind, Encoding,
    Operator, Parser, Payload,
};

use crate::imports::allowed_interface;
use crate::limits::{CONTAINER_DEPTH, EXPRESSION_DEPTH, SOURCE_BYTES};

/// Component and core instance declarations after expansion, including synthetic
/// instances. This leaves room for adapters above the 32 live core instances.
const EXPANDED_INSTANCES: usize = 128;
/// Bound repeated translation of a large definition as well as tiny instances.
const EXPANDED_BYTES: usize = 8 * SOURCE_BYTES;

/// Why a binary component cannot be expanded within the admission bounds.
#[derive(Debug, thiserror::Error)]
pub(super) enum AdmissionError {
    /// The binary parser encountered invalid syntax.
    #[error("invalid WebAssembly binary: {0}")]
    Binary(#[from] wasmparser::BinaryReaderError),
    /// The binary is a core module rather than a component.
    #[error("expected a WebAssembly component, not a core module")]
    NotComponent,
    /// Component or core module nesting exceeded the container allowance.
    #[error("component nesting exceeds {CONTAINER_DEPTH} levels")]
    Container,
    /// A function has too many nested structured expressions.
    #[error("expression nesting exceeds {EXPRESSION_DEPTH} levels")]
    Expression,
    /// Component expansion would create too many instances.
    #[error("expanded instance count exceeds {EXPANDED_INSTANCES}")]
    Instances,
    /// Expanded component bodies consume too many bytes.
    #[error("expanded component input exceeds {EXPANDED_BYTES} bytes")]
    ExpandedBytes,
    /// The root imports an unreviewed name or item kind.
    #[error("refused import `{0}`")]
    Import(String),
    /// An instantiation target cannot be found in the binary.
    #[error("component instantiation target cannot be resolved from the admitted binary")]
    Unresolved,
}

/// Only component and instance values participate in expansion. Other types
/// are checked by Wasmtime after this bounded inspection.
#[derive(Copy, Clone)]
enum Value {
    Component { body: usize, scope: usize },
    Instance(usize),
    Opaque,
}

/// The two component index spaces needed by bounded expansion.
#[derive(Copy, Clone)]
enum Kind {
    Component,
    Instance,
}

impl Kind {
    fn from_external(kind: ComponentExternalKind) -> Option<Self> {
        match kind {
            ComponentExternalKind::Component => Some(Self::Component),
            ComponentExternalKind::Instance => Some(Self::Instance),
            _ => None,
        }
    }
}

enum Operation<'a> {
    Define(usize),
    Import {
        name: &'a str,
        kind: Kind,
    },
    Export {
        name: &'a str,
        kind: Kind,
        index: u32,
    },
    OuterAlias {
        count: u32,
        index: u32,
    },
    InstanceAlias {
        kind: Kind,
        instance: u32,
        name: &'a str,
    },
    Instance(ComponentInstance<'a>),
    CoreInstances(usize),
}

struct Body<'a> {
    bytes: usize,
    operations: Vec<Operation<'a>>,
}

type Items<'a> = BTreeMap<&'a str, Value>;

#[derive(Default)]
struct Scope<'a> {
    parent: Option<usize>,
    components: Vec<Value>,
    instances: Vec<Value>,
    arguments: Items<'a>,
    exports: Items<'a>,
}

impl Scope<'_> {
    fn get(&self, kind: Kind, index: u32) -> Value {
        let values = match kind {
            Kind::Component => &self.components,
            Kind::Instance => &self.instances,
        };
        values.get(index as usize).copied().unwrap_or(Value::Opaque)
    }

    fn insert(&mut self, kind: Kind, value: Value) {
        match kind {
            Kind::Component => self.components.push(value),
            Kind::Instance => self.instances.push(value),
        }
    }
}

struct Frame {
    body: usize,
    scope: usize,
    next: usize,
}

/// Count containers, expression nesting and expanded instance declarations
/// before the JIT sees the binary. Wasmtime subsequently validates its types.
///
/// # Errors
/// Returns the syntax, import, expansion or nesting reason for an admission
/// refusal.
pub(super) fn check(bytes: &[u8]) -> Result<(), AdmissionError> {
    let bodies = read_bodies(bytes)?;
    count_expansion(&bodies)
}

fn read_bodies(bytes: &[u8]) -> Result<Vec<Body<'_>>, AdmissionError> {
    let mut bodies = vec![Body {
        bytes: bytes.len(),
        operations: Vec::new(),
    }];
    let mut containers = Vec::new();
    let mut next_body = 0;
    for payload in Parser::new(0).parse_all(bytes) {
        let payload = payload?;
        match payload {
            Payload::Version { encoding, .. } => {
                if containers.is_empty() && encoding != Encoding::Component {
                    return Err(AdmissionError::NotComponent);
                }
                containers.push(match encoding {
                    Encoding::Component => Some(next_body),
                    Encoding::Module => None,
                });
                if containers.len() > CONTAINER_DEPTH {
                    return Err(AdmissionError::Container);
                }
            }
            Payload::End(_) => {
                containers.pop();
            }
            Payload::CodeSectionEntry(body) => {
                let mut reader = body.get_operators_reader()?;
                let mut depth = 0usize;
                while !reader.eof() {
                    match reader.read()? {
                        Operator::Block { .. }
                        | Operator::Loop { .. }
                        | Operator::If { .. }
                        | Operator::Try { .. }
                        | Operator::TryTable { .. } => {
                            depth += 1;
                            if depth > EXPRESSION_DEPTH {
                                return Err(AdmissionError::Expression);
                            }
                        }
                        Operator::End | Operator::Delegate { .. } => {
                            depth = depth.saturating_sub(1);
                        }
                        _ => {}
                    }
                }
            }
            _ => {
                let Some(Some(body)) = containers.last().copied() else {
                    continue;
                };
                if let Payload::ComponentSection {
                    unchecked_range, ..
                } = payload
                {
                    next_body = bodies.len();
                    bodies[body].operations.push(Operation::Define(next_body));
                    bodies.push(Body {
                        bytes: usize::try_from(
                            unchecked_range.end.saturating_sub(unchecked_range.start),
                        )
                        .unwrap_or(usize::MAX),
                        operations: Vec::new(),
                    });
                    continue;
                }
                let operations = &mut bodies[body].operations;
                match payload {
                    Payload::ComponentImportSection(section) => {
                        for import in section {
                            let import = import?;
                            if body == 0
                                && (!allowed_interface(import.name.name)
                                    || import.ty.kind() != ComponentExternalKind::Instance)
                            {
                                return Err(AdmissionError::Import(import.name.name.to_owned()));
                            }
                            if let Some(kind) = Kind::from_external(import.ty.kind()) {
                                operations.push(Operation::Import {
                                    name: import.name.name,
                                    kind,
                                });
                            }
                        }
                    }
                    Payload::ComponentExportSection(section) => {
                        for export in section {
                            let export = export?;
                            if let Some(kind) = Kind::from_external(export.kind) {
                                operations.push(Operation::Export {
                                    name: export.name.name,
                                    kind,
                                    index: export.index,
                                });
                            }
                        }
                    }
                    Payload::ComponentAliasSection(section) => {
                        for alias in section {
                            match alias? {
                                ComponentAlias::Outer {
                                    kind: ComponentOuterAliasKind::Component,
                                    count,
                                    index,
                                } => operations.push(Operation::OuterAlias { count, index }),
                                ComponentAlias::InstanceExport {
                                    kind,
                                    instance_index,
                                    name,
                                } => {
                                    if let Some(kind) = Kind::from_external(kind) {
                                        operations.push(Operation::InstanceAlias {
                                            kind,
                                            instance: instance_index,
                                            name,
                                        });
                                    }
                                }
                                _ => {}
                            }
                        }
                    }
                    Payload::ComponentInstanceSection(section) => {
                        for instance in section {
                            operations.push(Operation::Instance(instance?));
                        }
                    }
                    Payload::InstanceSection(section) => {
                        operations.push(Operation::CoreInstances(section.count() as usize));
                    }
                    _ => {}
                }
            }
        }
    }
    Ok(bodies)
}

fn charge(
    total: &mut usize,
    amount: usize,
    maximum: usize,
    error: AdmissionError,
) -> Result<(), AdmissionError> {
    *total = total.saturating_add(amount);
    if *total > maximum { Err(error) } else { Ok(()) }
}

/// Follow only component/instance identities with an explicit bounded frame
/// stack. A component definition captures its lexical scope by index. The
/// frame's index spaces remain available to outer aliases after it finishes.
fn count_expansion(bodies: &[Body<'_>]) -> Result<(), AdmissionError> {
    let mut scopes = vec![Scope::default()];
    let mut instances: Vec<Items<'_>> = Vec::new();
    let mut frames = vec![Frame {
        body: 0,
        scope: 0,
        next: 0,
    }];
    let mut expanded = 1;
    let mut expanded_bytes = bodies[0].bytes;
    while let Some(frame) = frames.last_mut() {
        let current = frame.scope;
        let Some(operation) = bodies[frame.body].operations.get(frame.next) else {
            frames.pop();
            if let Some(parent) = frames.last() {
                let index = instances.len();
                instances.push(std::mem::take(&mut scopes[current].exports));
                scopes[parent.scope].instances.push(Value::Instance(index));
            }
            continue;
        };
        frame.next += 1;
        match operation {
            Operation::Define(body) => scopes[current].components.push(Value::Component {
                body: *body,
                scope: current,
            }),
            Operation::Import { name, kind } => {
                let value = scopes[current]
                    .arguments
                    .get(*name)
                    .copied()
                    .unwrap_or(Value::Opaque);
                scopes[current].insert(*kind, value);
            }
            Operation::Export { name, kind, index } => {
                let value = scopes[current].get(*kind, *index);
                scopes[current].exports.insert(*name, value);
                // Exports also introduce an alias into the corresponding index space.
                scopes[current].insert(*kind, value);
            }
            Operation::OuterAlias { count, index } => {
                let mut scope = current;
                for _ in 0..*count {
                    scope = scopes[scope].parent.ok_or(AdmissionError::Unresolved)?;
                }
                let value = scopes[scope].get(Kind::Component, *index);
                scopes[current].insert(Kind::Component, value);
            }
            Operation::InstanceAlias {
                kind,
                instance,
                name,
            } => {
                let value = match scopes[current].get(Kind::Instance, *instance) {
                    Value::Instance(index) => instances[index]
                        .get(*name)
                        .copied()
                        .unwrap_or(Value::Opaque),
                    _ => Value::Opaque,
                };
                scopes[current].insert(*kind, value);
            }
            Operation::CoreInstances(count) => charge(
                &mut expanded,
                *count,
                EXPANDED_INSTANCES,
                AdmissionError::Instances,
            )?,
            Operation::Instance(instance) => {
                charge(
                    &mut expanded,
                    1,
                    EXPANDED_INSTANCES,
                    AdmissionError::Instances,
                )?;
                match instance {
                    ComponentInstance::Instantiate {
                        component_index,
                        args,
                    } => {
                        let Value::Component { body, scope } =
                            scopes[current].get(Kind::Component, *component_index)
                        else {
                            return Err(AdmissionError::Unresolved);
                        };
                        charge(
                            &mut expanded_bytes,
                            bodies[body].bytes,
                            EXPANDED_BYTES,
                            AdmissionError::ExpandedBytes,
                        )?;
                        let arguments = args
                            .iter()
                            .filter_map(|arg| {
                                Kind::from_external(arg.kind)
                                    .map(|kind| (arg.name, scopes[current].get(kind, arg.index)))
                            })
                            .collect();
                        let index = scopes.len();
                        scopes.push(Scope {
                            parent: Some(scope),
                            arguments,
                            ..Scope::default()
                        });
                        frames.push(Frame {
                            body,
                            scope: index,
                            next: 0,
                        });
                    }
                    ComponentInstance::FromExports(exports) => {
                        let index = instances.len();
                        instances.push(
                            exports
                                .iter()
                                .filter_map(|export| {
                                    Kind::from_external(export.kind).map(|kind| {
                                        (export.name.name, scopes[current].get(kind, export.index))
                                    })
                                })
                                .collect(),
                        );
                        scopes[current].instances.push(Value::Instance(index));
                    }
                }
            }
        }
    }
    Ok(())
}
