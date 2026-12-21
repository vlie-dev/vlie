// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The position rule (REQ-3951): each scenario draws its sites from one category
//! of facts, and the same revision gives the same sites on every machine.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use rustc_hash::FxHashMap;

use super::Facts;
use super::schema::{Decl, Pos, Ref, Span};

/// The kinds of declaration that name a type.
pub(super) const TYPE_KINDS: &[&str] = &["class", "interface", "enum", "record", "annotation"];

/// The methods of `java.lang.Object` a class can override.
const OBJECT_METHODS: &[&str] = &["clone", "equals", "finalize", "hashCode", "toString"];

/// The kinds of declaration that are a local variable or a parameter.
pub(super) const LOCAL_KINDS: &[&str] = &["local", "param", "lambda_param"];

/// A kind of site a scenario draws positions from, named for what is at the
/// position. The scenario identifiers are RES-1050's catalog.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Category {
    /// Just after the `.` of `local.member`, `param.member` or `field.member`;
    /// expects the member written there (E1, E2, C2, E17).
    MemberSelect,
    /// Just after the `.` of `Type.member`; expects the static member (E3).
    StaticSelect,
    /// Just after the `::` of a method reference; expects its method (E12).
    MethodReference,
    /// Just after the `.` of `x.member` where `x` is an implicitly typed lambda
    /// parameter; expects the member (E10).
    LambdaParameterSelect,
    /// Just after the `.` that follows a call returning a parameterized type,
    /// as in `list.stream().map(f).`; expects the member (E11).
    GenericChain,
    /// The start of a method body's last statement; expects a local, a
    /// parameter, or else a field in scope there (E4).
    UnqualifiedName,
    /// The same statement starts; expects the keywords `if` and `return` (E7).
    StatementStart,
    /// The class name after `new`; expects that name (E6).
    ConstructorCall,
    /// The annotation name after `@`; expects that name (E8).
    AnnotationName,
    /// Just after the `@` of a documentation block tag; expects the tag (E9).
    JavadocTag,
    /// Inside a one-line string literal; expects an empty list (E14).
    StringLiteral,
    /// At the end of a line comment's first plain word; expects an empty
    /// list (E14).
    LineComment,
    /// At the end of the first plain word of a block comment, away from `@`,
    /// `#`, `{@` and `<`; expects an empty list (E14). A documentation
    /// comment is no site, because servers complete its words to types and
    /// tags.
    BlockComment,
    /// Just before a class body's closing brace; expects an inherited method
    /// the class can override and doesn't, one `Object` doesn't declare where
    /// there is one (E13, REQ-4008).
    OverrideSite,
    /// Just after the `(` of a call to a method with overloads; expects a
    /// signature naming it, active parameter 0 (F1).
    OverloadedCall,
    /// The second argument of a call; expects active parameter 1 (F2).
    SecondArgument,
    /// A call's method name, when the method is declared in the project;
    /// expects its declaration and return type (B3, F3, G1 methods, I5).
    CallSite,
    /// A use of a local variable or parameter; expects its declaration and
    /// every occurrence in the file (G1 locals, G6 local, G7, I1, I2, L5).
    LocalIdentifier,
    /// A use of a field declared in the project; expects its declaration
    /// (G1 fields).
    FieldIdentifier,
    /// A use of a local or parameter of a parameterized type; expects its type
    /// with the type arguments (F5).
    GenericLocal,
    /// A use of a type declared in the project; expects its declaration (G1).
    TypeName,
    /// A use of a JDK type; expects its binary name (F4, G3).
    JdkType,
    /// A use of a type from a classpath archive; expects its binary name (G2).
    LibraryType,
    /// A use of a variable whose type is an interface declared in the project;
    /// expects the interface's declaration (G4).
    InterfaceTypedVariable,
    /// A use of a private method or field; expects its declaration and every
    /// occurrence (G6 private, I1, I2).
    PrivateMember,
    /// A use of a public method declared in the project; expects its
    /// declaration and its occurrences, a subset on a common name (G6, I1, I2).
    PublicMember,
    /// The name of a type, method or field declaration; expects the name's
    /// range and every occurrence (I1, I2).
    DeclarationName,
    /// A top-level type's name; expects the type and its file (A2, H3, H4, H5).
    TopLevelType,
    /// An interface's name, when a project class implements it; expects every
    /// implementing class, directly or through a supertype (G5).
    InterfaceWithImplementors,
    /// A method's name, when the project calls it; expects every call (G8,
    /// J2).
    MethodWithCallers,
    /// A method's name, when the project calls it and javac breaks every call
    /// once a parameter is added: the method overrides, implements or hides
    /// no supertype method, and no call reaches it among several overloads;
    /// expects every call (C3, D2, REQ-3994).
    SignatureEdit,
    /// A type's name, when it has a supertype other than `Object`; expects its
    /// direct supertypes (G9).
    TypeHierarchy,
    /// The start of a file; expects the names it declares (H1, H2, A3, B2).
    SourceFile,
    /// A single-type import's name, when it imports a top-level type the file
    /// uses; expects every use (I3, I4, C4, E15).
    ImportedType,
    /// A statement label, or its name in a `break` or `continue`; expects the
    /// label and every `break` and `continue` naming it (K3, REQ-4010).
    StatementLabel,
}

impl Category {
    /// Every category, in declaration order.
    #[cfg(test)]
    pub(crate) const ALL: [Category; 35] = [
        Category::MemberSelect,
        Category::StaticSelect,
        Category::MethodReference,
        Category::LambdaParameterSelect,
        Category::GenericChain,
        Category::UnqualifiedName,
        Category::StatementStart,
        Category::ConstructorCall,
        Category::AnnotationName,
        Category::JavadocTag,
        Category::StringLiteral,
        Category::LineComment,
        Category::BlockComment,
        Category::OverrideSite,
        Category::OverloadedCall,
        Category::SecondArgument,
        Category::CallSite,
        Category::LocalIdentifier,
        Category::FieldIdentifier,
        Category::GenericLocal,
        Category::TypeName,
        Category::JdkType,
        Category::LibraryType,
        Category::InterfaceTypedVariable,
        Category::PrivateMember,
        Category::PublicMember,
        Category::DeclarationName,
        Category::TopLevelType,
        Category::InterfaceWithImplementors,
        Category::MethodWithCallers,
        Category::SignatureEdit,
        Category::TypeHierarchy,
        Category::SourceFile,
        Category::ImportedType,
        Category::StatementLabel,
    ];
}

/// A file and a range in it.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Location {
    /// The absolute path.
    pub(crate) file: PathBuf,
    /// The identifier's range.
    pub(crate) range: Span,
}

/// What a site's symbol resolves to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Target {
    /// The symbol's simple name.
    pub(crate) name: String,
    /// Its declaration's name, when the project declares it.
    pub(crate) location: Option<Location>,
    /// The binary name of the outermost type declaring it.
    pub(crate) class_name: Option<String>,
    /// A variable's type or a method's return type, as javac prints it.
    pub(crate) type_text: Option<String>,
    /// Its declaration and every reference javac resolved to it, in order.
    pub(crate) occurrences: Vec<Location>,
}

/// The answer a site expects.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Expected {
    /// A completion item with this label.
    Label(String),
    /// Completion items with each of these labels.
    Labels(Vec<String>),
    /// No completion items.
    Empty,
    /// The symbol at the site.
    Target(Target),
    /// A signature naming `name`, with `active_parameter` active.
    Signature { name: String, active_parameter: u32 },
    /// The name of every implementing class.
    Implementors(Vec<Location>),
    /// The binary names of the direct supertypes.
    Supertypes(Vec<String>),
    /// Every call of the method.
    Callers(Vec<Location>),
    /// The names the file declares.
    Symbols(Vec<String>),
}

/// One position a scenario requests at, and the answer it expects.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Site {
    /// The absolute path.
    pub(crate) file: PathBuf,
    /// The LSP position, UTF-16 columns.
    pub(crate) position: Pos,
    /// What a correct server answers there.
    pub(crate) expected: Expected,
}

/// The name a signature for `call` carries: the method's name, or for a
/// constructor, which `this(...)`, `super(...)` and `new` call, its class's
/// simple name, because a signature names a constructor by its class.
fn signature_name(call: &super::schema::Call) -> String {
    if call.callee_kind != "constructor" {
        return call.name.clone();
    }
    let owner = call.callee.split('#').next().unwrap_or(&call.callee);
    owner.rsplit(['.', '$']).next().unwrap_or(owner).to_string()
}

/// Whether `outer` holds all of `inner`.
fn encloses(outer: Span, inner: Span) -> bool {
    (outer.0, outer.1) <= (inner.0, inner.1) && (inner.2, inner.3) <= (outer.2, outer.3)
}

/// The position rule, as the comparison's record states it.
pub(crate) fn rule_description() -> &'static str {
    "Each category's sites are sorted by the file's path relative to the project, \
     then by line and UTF-16 column, which is byte-offset order, and a second site \
     at one position is dropped. With n sites and a count c, the sites at indices \
     floor(i * (n - 1) / (c - 1)) for i in 0..c are taken: the first, the last and \
     evenly spaced ones between. With c >= n every site is taken, with c = 1 the \
     first, and with c = 0 none."
}

/// The indices the rule takes from `n` sorted sites for a count of `count`.
pub(super) fn spread(n: usize, count: usize) -> Vec<usize> {
    match (n, count) {
        (0, _) | (_, 0) => Vec::new(),
        _ if count >= n => (0..n).collect(),
        (_, 1) => vec![0],
        _ => (0..count).map(|i| i * (n - 1) / (count - 1)).collect(),
    }
}

/// A candidate before the rule orders it: the relative file, the position and
/// the expected answer.
pub(super) type Candidate = (String, Pos, Expected);

impl Facts {
    /// The sites of `category` the position rule takes for `count`.
    pub(crate) fn positions(&self, category: Category, count: usize) -> Vec<Site> {
        self.sites(self.candidates(category), count)
    }

    /// The sites the position rule takes from `candidates` for `count`.
    pub(super) fn sites(&self, mut candidates: Vec<Candidate>, count: usize) -> Vec<Site> {
        candidates.sort_by(|a, b| (&a.0, a.1).cmp(&(&b.0, b.1)));
        candidates.dedup_by(|a, b| a.0 == b.0 && a.1 == b.1);
        spread(candidates.len(), count)
            .into_iter()
            .map(|i| {
                let (file, position, expected) = candidates[i].clone();
                Site {
                    file: self.absolute(&file),
                    position,
                    expected,
                }
            })
            .collect()
    }

    /// The largest file of at most `max_lines` lines, expecting its names (A2, A3, H1).
    pub(crate) fn largest_file(&self, max_lines: u32) -> Option<Site> {
        let file = self
            .files
            .iter()
            .filter(|f| f.lines <= max_lines)
            .max_by(|a, b| a.chars.cmp(&b.chars).then_with(|| b.file.cmp(&a.file)))?;
        Some(self.file_site(&file.file))
    }

    /// The smallest file that declares a type, expecting its names (A3, H2).
    pub(crate) fn smallest_class_file(&self) -> Option<Site> {
        let declares: BTreeSet<&str> = self
            .decls
            .iter()
            .filter(|d| d.top)
            .map(|d| d.file.as_str())
            .collect();
        let file = self
            .files
            .iter()
            .filter(|f| declares.contains(f.file.as_str()))
            .min_by(|a, b| a.chars.cmp(&b.chars).then_with(|| a.file.cmp(&b.file)))?;
        Some(self.file_site(&file.file))
    }

    fn file_site(&self, file: &str) -> Site {
        Site {
            file: self.absolute(file),
            position: Pos(0, 0),
            expected: Expected::Symbols(self.declared_names(file)),
        }
    }

    /// The names of the types, methods and fields a file declares as members,
    /// sorted: what a document outline lists. A declaration inside a method,
    /// a constructor or a field's initializer, such as an anonymous or a local
    /// class's member, isn't one, because no outline lists the inside of a
    /// body.
    fn declared_names(&self, file: &str) -> Vec<String> {
        let in_file: Vec<_> = self
            .decls
            .iter()
            .filter(|d| d.file == file && !LOCAL_KINDS.contains(&d.kind.as_str()))
            .filter(|d| d.kind != "type_param")
            .collect();
        let bodies: Vec<Span> = in_file
            .iter()
            .filter(|d| ["method", "constructor", "field"].contains(&d.kind.as_str()))
            .map(|d| d.range)
            .collect();
        let names: BTreeSet<&str> = in_file
            .iter()
            .filter(|d| {
                !bodies
                    .iter()
                    .any(|b| *b != d.range && encloses(*b, d.range))
            })
            .map(|d| d.name.as_str())
            .collect();
        names.into_iter().map(str::to_string).collect()
    }

    pub(super) fn location(&self, file: &str, range: Span) -> Location {
        Location {
            file: self.absolute(file),
            range,
        }
    }

    /// The declaration of each project symbol, keyed by its file and symbol.
    pub(super) fn decl_index(&self) -> FxHashMap<(&str, &str), &Decl> {
        self.decls
            .iter()
            .map(|d| ((d.file.as_str(), d.sym.as_str()), d))
            .collect()
    }

    /// The references to each project symbol, keyed as [`Self::decl_index`].
    pub(super) fn ref_index(&self) -> FxHashMap<(&str, &str), Vec<&Ref>> {
        let mut index: FxHashMap<(&str, &str), Vec<&Ref>> = FxHashMap::default();
        for r in &self.refs {
            if let Some(file) = &r.target_file {
                index
                    .entry((file.as_str(), r.sym.as_str()))
                    .or_default()
                    .push(r);
            }
        }
        index
    }

    /// The declaration and the references of a project symbol, in path order.
    pub(super) fn occurrences(
        &self,
        decl: &Decl,
        refs: &FxHashMap<(&str, &str), Vec<&Ref>>,
    ) -> Vec<Location> {
        let mut out = vec![self.location(&decl.file, decl.name_range)];
        if let Some(found) = refs.get(&(decl.file.as_str(), decl.sym.as_str())) {
            out.extend(found.iter().map(|r| self.location(&r.file, r.range)));
        }
        out.sort();
        out.dedup();
        out
    }

    /// A reference's expected answer, or `None` when its declaration is
    /// missing from the facts, as for a member javac generates.
    fn ref_target(
        &self,
        r: &Ref,
        decls: &FxHashMap<(&str, &str), &Decl>,
        refs: &FxHashMap<(&str, &str), Vec<&Ref>>,
    ) -> Option<Target> {
        let decl = match &r.target_file {
            Some(file) => Some(*decls.get(&(file.as_str(), r.sym.as_str()))?),
            None => None,
        };
        Some(Target {
            name: r.name.clone(),
            location: decl.map(|d| self.location(&d.file, d.name_range)),
            class_name: r.class_name.clone(),
            type_text: r.type_text.clone(),
            occurrences: decl.map(|d| self.occurrences(d, refs)).unwrap_or_default(),
        })
    }

    /// The candidates for references that `keep` admits, with their targets.
    fn ref_candidates(&self, keep: impl Fn(&Ref, Option<&Decl>) -> bool) -> Vec<Candidate> {
        let decls = self.decl_index();
        let refs = self.ref_index();
        self.refs
            .iter()
            .filter(|r| {
                let decl = r
                    .target_file
                    .as_ref()
                    .and_then(|f| decls.get(&(f.as_str(), r.sym.as_str())).copied());
                keep(r, decl)
            })
            .filter_map(|r| {
                let target = self.ref_target(r, &decls, &refs)?;
                Some((r.file.clone(), r.range.start(), Expected::Target(target)))
            })
            .collect()
    }

    pub(super) fn candidates(&self, category: Category) -> Vec<Candidate> {
        let label = |file: &str, pos: Pos, name: &str| {
            (file.to_string(), pos, Expected::Label(name.to_string()))
        };
        let selects = |keep: &dyn Fn(&super::schema::Select) -> bool| -> Vec<Candidate> {
            self.selects
                .iter()
                .filter(|s| keep(s))
                .map(|s| label(&s.file, s.pos, &s.name))
                .collect()
        };
        match category {
            Category::MemberSelect => selects(&|s| {
                s.kind == "member"
                    && ["local", "param", "field"].contains(&s.receiver_kind.as_str())
            }),
            Category::StaticSelect => selects(&|s| s.kind == "static"),
            Category::MethodReference => selects(&|s| s.kind == "method_ref" && s.name != "new"),
            Category::LambdaParameterSelect => {
                selects(&|s| s.kind == "member" && s.receiver_kind == "lambda_param")
            }
            Category::GenericChain => selects(&|s| {
                s.kind == "member" && s.receiver_kind == "call" && s.receiver.contains('<')
            }),
            Category::UnqualifiedName => self
                .scopes
                .iter()
                .filter_map(|s| {
                    let name = s.locals.first().or(s.fields.first())?;
                    Some(label(&s.file, s.pos, name))
                })
                .collect(),
            Category::StatementStart => self
                .scopes
                .iter()
                .map(|s| {
                    let keywords = vec!["if".to_string(), "return".to_string()];
                    (s.file.clone(), s.pos, Expected::Labels(keywords))
                })
                .collect(),
            Category::ConstructorCall => self
                .calls
                .iter()
                .filter(|c| c.ctx == "new")
                .map(|c| label(&c.file, c.range.start(), &c.name))
                .collect(),
            Category::AnnotationName => self
                .refs
                .iter()
                .filter(|r| r.ctx == "annotation")
                .map(|r| label(&r.file, r.range.start(), &r.name))
                .collect(),
            Category::JavadocTag => self
                .tags
                .iter()
                .map(|t| label(&t.file, t.at.shifted(1), &t.name))
                .collect(),
            Category::StringLiteral => self
                .lits
                .iter()
                .filter(|l| l.range.0 == l.range.2 && l.range.3 >= l.range.1 + 2)
                .map(|l| (l.file.clone(), l.range.start().shifted(1), Expected::Empty))
                .collect(),
            Category::LineComment => self.comment_sites(|kind| kind == "line"),
            Category::BlockComment => self.comment_sites(|kind| kind == "block"),
            Category::OverrideSite => self
                .supers
                .iter()
                .filter(|s| s.kind != "interface" && s.kind != "annotation")
                .filter_map(|s| {
                    // Every class can override `Object`'s methods, so one of
                    // its own supertypes' says more about the server.
                    let own = s
                        .overridable
                        .iter()
                        .find(|m| !OBJECT_METHODS.contains(&m.as_str()));
                    Some(label(&s.file, s.body_end, own.or(s.overridable.first())?))
                })
                .collect(),
            Category::OverloadedCall => self
                .calls
                .iter()
                .filter(|c| c.ctx == "call" && c.overloads >= 2)
                .filter_map(|c| {
                    let expected = Expected::Signature {
                        name: signature_name(c),
                        active_parameter: 0,
                    };
                    Some((c.file.clone(), c.paren?, expected))
                })
                .collect(),
            Category::SecondArgument => self
                .calls
                .iter()
                .filter(|c| c.ctx == "call" && c.args.len() >= 2)
                .map(|c| {
                    let expected = Expected::Signature {
                        name: signature_name(c),
                        active_parameter: 1,
                    };
                    (c.file.clone(), c.args[1], expected)
                })
                .collect(),
            Category::CallSite => {
                self.ref_candidates(|r, d| r.target_kind == "method" && d.is_some())
            }
            Category::LocalIdentifier => self.ref_candidates(|r, d| {
                LOCAL_KINDS.contains(&r.target_kind.as_str()) && d.is_some()
            }),
            Category::FieldIdentifier => self.ref_candidates(|r, d| {
                ["field", "enum_constant"].contains(&r.target_kind.as_str()) && d.is_some()
            }),
            Category::GenericLocal => self.ref_candidates(|r, d| {
                LOCAL_KINDS.contains(&r.target_kind.as_str())
                    && d.is_some()
                    && r.type_text.as_deref().is_some_and(|t| t.contains('<'))
            }),
            Category::TypeName => self.ref_candidates(|r, d| {
                TYPE_KINDS.contains(&r.target_kind.as_str()) && r.ctx == "other" && d.is_some()
            }),
            Category::JdkType => self.ref_candidates(|r, _| {
                TYPE_KINDS.contains(&r.target_kind.as_str()) && r.origin == "jdk"
            }),
            Category::LibraryType => self.ref_candidates(|r, _| {
                TYPE_KINDS.contains(&r.target_kind.as_str()) && r.origin == "classpath"
            }),
            Category::InterfaceTypedVariable => self.interface_typed_variables(),
            Category::PrivateMember => self.ref_candidates(|r, d| {
                ["method", "field"].contains(&r.target_kind.as_str())
                    && d.is_some_and(|d| d.access == "private")
            }),
            Category::PublicMember => self.ref_candidates(|r, d| {
                r.target_kind == "method" && d.is_some_and(|d| d.access == "public")
            }),
            Category::DeclarationName => {
                let refs = self.ref_index();
                self.decls
                    .iter()
                    .filter(|d| {
                        TYPE_KINDS.contains(&d.kind.as_str())
                            || d.kind == "method"
                            || d.kind == "field"
                    })
                    .map(|d| {
                        (
                            d.file.clone(),
                            d.name_range.start(),
                            self.decl_target(d, &refs),
                        )
                    })
                    .collect()
            }
            Category::TopLevelType => {
                let refs = self.ref_index();
                self.decls
                    .iter()
                    .filter(|d| d.top)
                    .map(|d| {
                        (
                            d.file.clone(),
                            d.name_range.start(),
                            self.decl_target(d, &refs),
                        )
                    })
                    .collect()
            }
            Category::InterfaceWithImplementors => self.implementors(),
            Category::MethodWithCallers => self.callers(false),
            Category::SignatureEdit => self.callers(true),
            Category::TypeHierarchy => self
                .supers
                .iter()
                .filter_map(|s| {
                    // Every class has `Object` above it, and servers differ
                    // on whether they list it, so it is no part of the
                    // answer a server must give.
                    let named: Vec<String> = s
                        .supers
                        .iter()
                        .filter(|t| *t != "java.lang.Object")
                        .cloned()
                        .collect();
                    (!named.is_empty()).then(|| {
                        (
                            s.file.clone(),
                            s.name_range.start(),
                            Expected::Supertypes(named),
                        )
                    })
                })
                .collect(),
            Category::SourceFile => self
                .files
                .iter()
                .map(|f| {
                    let names = Expected::Symbols(self.declared_names(&f.file));
                    (f.file.clone(), Pos(0, 0), names)
                })
                .collect(),
            Category::ImportedType => self.imported_types(),
            Category::StatementLabel => self.label_sites(),
        }
    }

    /// Each statement label and each `break` and `continue` naming it, each
    /// expecting the label and every use.
    fn label_sites(&self) -> Vec<Candidate> {
        let mut out = Vec::new();
        for label in &self.labels {
            let mut occurrences: Vec<Location> = std::iter::once(label.name_range)
                .chain(label.uses.iter().copied())
                .map(|range| self.location(&label.file, range))
                .collect();
            occurrences.sort();
            let target = Target {
                name: label.name.clone(),
                location: Some(self.location(&label.file, label.name_range)),
                class_name: None,
                type_text: None,
                occurrences,
            };
            for range in std::iter::once(label.name_range).chain(label.uses.iter().copied()) {
                out.push((
                    label.file.clone(),
                    range.start(),
                    Expected::Target(target.clone()),
                ));
            }
        }
        out
    }

    /// The word ends inside the comments whose kind `keep` admits.
    fn comment_sites(&self, keep: impl Fn(&str) -> bool) -> Vec<Candidate> {
        self.comments
            .iter()
            .filter(|c| keep(&c.kind))
            .filter_map(|c| Some((c.file.clone(), c.inside?, Expected::Empty)))
            .collect()
    }

    /// The `count` statement starts whose scope holds the most names, locals
    /// and fields together, most first, ties in path and position order; each
    /// expects a local, a parameter, or else a field in scope there (E16).
    pub(crate) fn largest_scopes(&self, count: usize) -> Vec<Site> {
        let mut scopes: Vec<&super::schema::ScopeFact> = self
            .scopes
            .iter()
            .filter(|s| !(s.locals.is_empty() && s.fields.is_empty()))
            .collect();
        scopes.sort_by(|a, b| {
            let size = |s: &super::schema::ScopeFact| s.locals.len() + s.fields.len();
            size(b)
                .cmp(&size(a))
                .then_with(|| (&a.file, a.pos).cmp(&(&b.file, b.pos)))
        });
        scopes.dedup_by(|a, b| a.file == b.file && a.pos == b.pos);
        scopes
            .into_iter()
            .take(count)
            .filter_map(|s| {
                let name = s.locals.first().or(s.fields.first())?;
                Some(Site {
                    file: self.absolute(&s.file),
                    position: s.pos,
                    expected: Expected::Label(name.clone()),
                })
            })
            .collect()
    }

    fn decl_target(&self, d: &Decl, refs: &FxHashMap<(&str, &str), Vec<&Ref>>) -> Expected {
        Expected::Target(Target {
            name: d.name.clone(),
            location: Some(self.location(&d.file, d.name_range)),
            class_name: None,
            type_text: d.type_text.clone(),
            occurrences: self.occurrences(d, refs),
        })
    }

    fn interface_typed_variables(&self) -> Vec<Candidate> {
        let interfaces: FxHashMap<&str, &Decl> = self
            .decls
            .iter()
            .filter(|d| d.kind == "interface")
            .map(|d| (d.sym.as_str(), d))
            .collect();
        let variable_kinds = ["local", "param", "lambda_param", "field"];
        self.refs
            .iter()
            .filter(|r| variable_kinds.contains(&r.target_kind.as_str()))
            .filter_map(|r| {
                let interface = interfaces.get(r.type_sym.as_deref()?)?;
                let target = Target {
                    name: interface.name.clone(),
                    location: Some(self.location(&interface.file, interface.name_range)),
                    class_name: Some(interface.sym.clone()),
                    type_text: r.type_text.clone(),
                    occurrences: Vec::new(),
                };
                Some((r.file.clone(), r.range.start(), Expected::Target(target)))
            })
            .collect()
    }

    /// Each project interface with the classes that implement it, directly or
    /// through a project supertype.
    fn implementors(&self) -> Vec<Candidate> {
        let by_sym: BTreeMap<&str, &super::schema::SuperFact> =
            self.supers.iter().map(|s| (s.sym.as_str(), s)).collect();
        let mut found: BTreeMap<&str, Vec<Location>> = BTreeMap::new();
        for class in self
            .supers
            .iter()
            .filter(|s| s.kind != "interface" && s.kind != "annotation")
        {
            let mut seen = BTreeSet::new();
            let mut work: Vec<&str> = class.supers.iter().map(String::as_str).collect();
            while let Some(sym) = work.pop() {
                if !seen.insert(sym) {
                    continue;
                }
                if let Some(s) = by_sym.get(sym) {
                    if s.kind == "interface" {
                        found
                            .entry(sym)
                            .or_default()
                            .push(self.location(&class.file, class.name_range));
                    }
                    work.extend(s.supers.iter().map(String::as_str));
                }
            }
        }
        found
            .into_iter()
            .filter_map(|(sym, mut classes)| {
                let interface = by_sym.get(sym)?;
                classes.sort();
                let expected = Expected::Implementors(classes);
                Some((
                    interface.file.clone(),
                    interface.name_range.start(),
                    expected,
                ))
            })
            .collect()
    }

    /// Each project method with every call of it, only those whose every call
    /// a signature edit breaks when `breaking_only` is set.
    fn callers(&self, breaking_only: bool) -> Vec<Candidate> {
        let mut calls: FxHashMap<(&str, &str), Vec<&super::schema::Call>> = FxHashMap::default();
        for c in self.calls.iter().filter(|c| c.callee_kind == "method") {
            if let Some(file) = &c.callee_file {
                calls
                    .entry((file.as_str(), c.callee.as_str()))
                    .or_default()
                    .push(c);
            }
        }
        self.decls
            .iter()
            .filter(|d| d.kind == "method")
            .filter_map(|d| {
                let of = calls.get(&(d.file.as_str(), d.sym.as_str()))?;
                if breaking_only && !super::edits::edit_breaks_every_call(d, of.iter().copied()) {
                    return None;
                }
                let mut found: Vec<Location> =
                    of.iter().map(|c| self.location(&c.file, c.range)).collect();
                found.sort();
                Some((
                    d.file.clone(),
                    d.name_range.start(),
                    Expected::Callers(found),
                ))
            })
            .collect()
    }

    /// Each single-type import of a top-level type with the uses of its type
    /// by simple name in its file. A member type's import is no site:
    /// completion leaves its import out by specification (REQ-4008).
    fn imported_types(&self) -> Vec<Candidate> {
        self.imports
            .iter()
            .filter(|i| !i.is_static)
            .filter_map(|i| {
                let sym = i.sym.as_deref().filter(|s| !s.contains('$'))?;
                let uses = self.import_uses(&i.file, sym);
                if uses.is_empty() {
                    return None;
                }
                let name = i.name.rsplit('.').next().unwrap_or(&i.name).to_string();
                let target = Target {
                    name,
                    location: None,
                    class_name: Some(sym.to_string()),
                    type_text: None,
                    occurrences: uses,
                };
                Some((i.file.clone(), i.range.start(), Expected::Target(target)))
            })
            .collect()
    }

    /// The references in `file` that name the type `sym` by its simple name.
    pub(super) fn import_uses(&self, file: &str, sym: &str) -> Vec<Location> {
        self.refs
            .iter()
            .filter(|r| r.file == file && r.sym == sym && !r.qualified)
            .map(|r| self.location(&r.file, r.range))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_constructor_call_s_signature_is_named_by_its_class() {
        let call: super::super::schema::Call = serde_json::from_value(serde_json::json!({
            "k": "call", "file": "A.java", "range": [1, 0, 1, 4], "caller": "p.A#m()",
            "callee": "p.Outer$Std#<init>(p.Name)", "callee_kind": "constructor",
            "name": "this", "ctx": "call", "paren": [1, 4], "args": [], "overloads": 2
        }))
        .unwrap();
        assert_eq!(signature_name(&call), "Std");
    }

    /// An outline lists members, so a method of an anonymous class inside
    /// another method's body isn't expected among a file's symbols.
    #[test]
    fn a_member_inside_a_body_is_not_an_expected_symbol() {
        let decl = |kind: &str, name: &str, range: [u32; 4]| {
            format!(
                r#"{{"k":"decl","file":"A.java","kind":"{kind}","name":"{name}","owner":"p","sym":"p.{name}","name_range":[{0},0,{0},1],"range":[{0},{1},{2},{3}],"access":"public","static":false,"top":false}}"#,
                range[0], range[1], range[2], range[3]
            )
        };
        let text = [
            decl("class", "A", [0, 0, 20, 1]),
            decl("field", "count", [1, 4, 1, 14]),
            decl("method", "run", [2, 4, 10, 5]),
            decl("method", "call", [4, 12, 6, 13]),
            r#"{"k":"summary","project":"p","jdk":"25","files":1,"errors":0,"unresolved":0,"max_unresolved":0}"#.to_string(),
        ]
        .join("\n");
        let facts = Facts::parse(std::path::Path::new("/p"), &text).unwrap();
        assert_eq!(facts.declared_names("A.java"), ["A", "count", "run"]);
    }

    /// Servers differ on whether they list `Object` among a class's
    /// supertypes, so the expectation names the others and a class with no
    /// other supertype is no site.
    #[test]
    fn a_type_hierarchy_site_expects_every_supertype_but_object() {
        let sup = |name: &str, supers: &str| {
            format!(
                r#"{{"k":"super","file":"A.java","sym":"p.{name}","name":"{name}","kind":"class","name_range":[1,6,1,7],"supers":{supers},"body_end":[2,0],"overridable":[]}}"#
            )
        };
        let text = [
            sup("A", r#"["java.lang.Object","p.Base","java.io.Serializable"]"#),
            sup("B", r#"["java.lang.Object"]"#),
            r#"{"k":"summary","project":"p","jdk":"25","files":1,"errors":0,"unresolved":0,"max_unresolved":0}"#.to_string(),
        ]
        .join("\n");
        let facts = Facts::parse(std::path::Path::new("/p"), &text).unwrap();
        let sites = facts.positions(Category::TypeHierarchy, 10);
        assert_eq!(sites.len(), 1);
        assert_eq!(
            sites[0].expected,
            Expected::Supertypes(vec![
                "p.Base".to_string(),
                "java.io.Serializable".to_string()
            ])
        );
    }

    const SUMMARY: &str = r#"{"k":"summary","project":"p","jdk":"25","files":1,"errors":0,"unresolved":0,"max_unresolved":0}"#;

    /// REQ-4008: completion leaves a member type's import out by
    /// specification, so no import site names a member type.
    #[test]
    fn an_import_site_names_no_member_type() {
        let text = [
            r#"{"k":"import","file":"A.java","name":"a.List","static":false,"range":[1,9,1,13],"sym":"a.List"}"#,
            r#"{"k":"import","file":"A.java","name":"a.Map.Entry","static":false,"range":[2,13,2,18],"sym":"a.Map$Entry"}"#,
            r#"{"k":"ref","file":"A.java","range":[5,4,5,8],"name":"List","sym":"a.List","target_kind":"interface","origin":"classpath","class":"a.List","qualified":false,"ctx":"other"}"#,
            r#"{"k":"ref","file":"A.java","range":[6,4,6,9],"name":"Entry","sym":"a.Map$Entry","target_kind":"interface","origin":"classpath","class":"a.Map","qualified":false,"ctx":"other"}"#,
            SUMMARY,
        ]
        .join("\n");
        let facts = Facts::parse(std::path::Path::new("/p"), &text).unwrap();
        let sites = facts.positions(Category::ImportedType, 10);
        let positions: Vec<Pos> = sites.iter().map(|s| s.position).collect();
        assert_eq!(positions, [Pos(1, 9)]);
    }

    /// REQ-4008: an override site expects a method `Object` doesn't
    /// declare where the class can override one, since every class can
    /// override `clone`.
    #[test]
    fn an_override_site_prefers_a_method_object_does_not_declare() {
        let sup = |name: &str, overridable: &str| {
            format!(
                r#"{{"k":"super","file":"A.java","sym":"p.{name}","name":"{name}","kind":"class","name_range":[1,6,1,7],"supers":["p.Base"],"body_end":[{0},0],"overridable":{overridable}}}"#,
                if name == "A" { 2 } else { 4 }
            )
        };
        let text = [
            sup(
                "A",
                r#"["clone","equals","finalize","hashCode","run","toString"]"#,
            ),
            sup("B", r#"["clone","equals","hashCode","toString"]"#),
            SUMMARY.to_string(),
        ]
        .join("\n");
        let facts = Facts::parse(std::path::Path::new("/p"), &text).unwrap();
        let labels: Vec<Expected> = facts
            .positions(Category::OverrideSite, 10)
            .into_iter()
            .map(|s| s.expected)
            .collect();
        assert_eq!(
            labels,
            [
                Expected::Label("run".into()),
                Expected::Label("clone".into())
            ]
        );
    }

    /// REQ-4010: linked editing is asked at a label and at each `break` and
    /// `continue` naming it, each expecting all of them.
    #[test]
    fn a_label_is_asked_at_its_declaration_and_every_use() {
        let text = [
            r#"{"k":"label","file":"A.java","name":"outer","name_range":[3,8,3,13],"uses":[[5,22,5,27],[6,25,6,30]]}"#,
            r#"{"k":"summary","project":"p","jdk":"25","files":1,"errors":0,"unresolved":0,"max_unresolved":0}"#,
        ]
        .join("\n");
        let facts = Facts::parse(std::path::Path::new("/p"), &text).unwrap();
        let sites = facts.positions(Category::StatementLabel, 10);
        let positions: Vec<Pos> = sites.iter().map(|s| s.position).collect();
        assert_eq!(positions, [Pos(3, 8), Pos(5, 22), Pos(6, 25)]);
        let all: Vec<Span> = vec![Span(3, 8, 3, 13), Span(5, 22, 5, 27), Span(6, 25, 6, 30)];
        for site in &sites {
            let Expected::Target(target) = &site.expected else {
                panic!("{site:?}")
            };
            assert_eq!(target.name, "outer");
            let ranges: Vec<Span> = target.occurrences.iter().map(|o| o.range).collect();
            assert_eq!(ranges, all);
        }
    }

    #[test]
    fn the_rule_takes_the_first_the_last_and_evenly_spaced_sites() {
        assert_eq!(spread(10, 4), vec![0, 3, 6, 9]);
        assert_eq!(spread(10, 2), vec![0, 9]);
        assert_eq!(spread(10, 1), vec![0]);
        assert_eq!(spread(3, 5), vec![0, 1, 2]);
        assert_eq!(spread(0, 5), Vec::<usize>::new());
        assert_eq!(spread(5, 0), Vec::<usize>::new());
        let many = spread(1000, 7);
        assert_eq!(many.first(), Some(&0));
        assert_eq!(many.last(), Some(&999));
        assert!(many.windows(2).all(|w| w[0] < w[1]));
    }

    #[test]
    fn the_rule_is_stated_for_the_record() {
        assert!(rule_description().contains("floor(i * (n - 1) / (c - 1))"));
    }
}
