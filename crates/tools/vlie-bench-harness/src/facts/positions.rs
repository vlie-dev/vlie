// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The position rule (REQ-3951): each scenario draws its sites from one category
//! of facts, and the same revision gives the same sites on every machine.

use std::collections::BTreeSet;
use std::path::PathBuf;

use rustc_hash::FxHashMap;

use super::Facts;
use super::check::simple_binary_name;
use super::schema::{Decl, Pos, Ref, Span};

mod private;
mod relations;

/// The kinds of declaration that name a type.
pub(super) const TYPE_KINDS: &[&str] = &["class", "interface", "enum", "record", "annotation"];

/// The methods of `java.lang.Object` a class can override.
const OBJECT_METHODS: &[&str] = &["clone", "equals", "finalize", "hashCode", "toString"];

/// The kinds of declaration that are a local variable or a parameter.
pub(super) const LOCAL_KINDS: &[&str] = &["local", "param", "lambda_param"];

/// A kind of site a scenario draws positions from, named for what is at the
/// position. The scenario identifiers are RES-1050's catalog.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum Category {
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
    pub const ALL: [Category; 35] = [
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
pub struct Location {
    /// The absolute path.
    pub file: PathBuf,
    /// The identifier's range.
    pub range: Span,
}

/// What a site's symbol resolves to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    /// The symbol's simple name.
    pub name: String,
    /// Its declaration's name, when the project declares it.
    pub location: Option<Location>,
    /// The binary name of the outermost type declaring it.
    pub class_name: Option<String>,
    /// A variable's type or a method's return type, as javac prints it.
    pub type_text: Option<String>,
    /// Its declaration and every reference javac resolved to it, in order.
    pub occurrences: Vec<Location>,
}

/// The answer a site expects.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Expected {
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
pub struct Site {
    /// The absolute path.
    pub file: PathBuf,
    /// The LSP position, UTF-16 columns.
    pub position: Pos,
    /// What a correct server answers there.
    pub expected: Expected,
}

/// The name a signature for `call` carries: the method's name, or for a
/// constructor, which `this(...)`, `super(...)` and `new` call, its class's
/// simple name, because a signature names a constructor by its class.
fn signature_name(call: &super::schema::Call) -> String {
    if call.callee_kind != "constructor" {
        return call.name.clone();
    }
    let owner = call.callee.split('#').next().unwrap_or(&call.callee);
    simple_binary_name(owner).to_string()
}

/// The position rule, as the comparison's record states it.
pub fn rule_description() -> &'static str {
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

/// A candidate before the rule orders it.
pub(super) struct Candidate<'a> {
    /// The path relative to the project.
    pub(super) file: &'a str,
    pub(super) at: Pos,
    pub(super) answer: Answer<'a>,
}

/// What a candidate expects. A symbol's answer holds every occurrence of it,
/// so building one for each candidate would cost each symbol's uses squared:
/// the rule takes its sites first, and only theirs are built.
pub(super) enum Answer<'a> {
    /// The answer itself.
    Known(Expected),
    /// The symbol a reference names, and its declaration in the project.
    Reference(&'a Ref, Option<&'a Decl>),
    /// The symbol a declaration names.
    Declaration(&'a Decl),
    /// The names the candidate's file declares.
    Outline,
}

/// The references to each project symbol, by its file and symbol.
pub(super) type RefIndex<'a> = FxHashMap<(&'a str, &'a str), Vec<&'a Ref>>;

/// The candidates the position rule takes for `count`, in its order.
pub(super) fn taken(mut candidates: Vec<Candidate<'_>>, count: usize) -> Vec<Candidate<'_>> {
    candidates.sort_by_key(|c| (c.file, c.at));
    candidates.dedup_by_key(|c| (c.file, c.at));
    let mut indices = spread(candidates.len(), count).into_iter().peekable();
    candidates
        .into_iter()
        .enumerate()
        .filter_map(|(i, candidate)| indices.next_if_eq(&i).map(|_| candidate))
        .collect()
}

impl Facts {
    /// The sites of `category` the position rule takes for `count`.
    pub fn positions(&self, category: Category, count: usize) -> Vec<Site> {
        self.sites(self.candidates(category), count)
    }

    /// Member selects inside a recorded executable block for a typing soak.
    pub fn soak_member_sites(&self, count: usize) -> Vec<Site> {
        let mut executable: FxHashMap<&str, Vec<Span>> = FxHashMap::default();
        for block in self.blocks.iter().filter(|b| b.kind != "type") {
            executable.entry(&block.file).or_default().push(block.range);
        }
        let mut candidates = self.candidates(Category::MemberSelect);
        candidates.retain(|c| {
            executable.get(c.file).is_some_and(|blocks| {
                blocks
                    .iter()
                    .any(|block| block.start().0 < c.at.0 && c.at < block.end())
            })
        });
        self.sites(candidates, count)
    }

    /// The sites the position rule takes from `candidates` for `count`.
    fn sites(&self, candidates: Vec<Candidate<'_>>, count: usize) -> Vec<Site> {
        let taken = taken(candidates, count);
        let refs = if taken.iter().any(|c| c.answer.declaration().is_some()) {
            self.ref_index()
        } else {
            RefIndex::default()
        };
        taken
            .into_iter()
            .map(|candidate| self.site(candidate, |decl| self.occurrences(decl, &refs)))
            .collect()
    }

    /// The site of `candidate`, whose symbol, when the project declares it,
    /// has the `occurrences` of its declaration.
    pub(super) fn site(
        &self,
        candidate: Candidate<'_>,
        occurrences: impl Fn(&Decl) -> Vec<Location>,
    ) -> Site {
        let expected = match candidate.answer {
            Answer::Known(expected) => expected,
            Answer::Reference(r, decl) => Expected::Target(Target {
                name: r.name.clone(),
                location: decl.map(|d| self.location(&d.file, d.name_range)),
                class_name: r.class_name.clone(),
                type_text: r.type_text.clone(),
                occurrences: decl.map(occurrences).unwrap_or_default(),
            }),
            Answer::Declaration(d) => Expected::Target(Target {
                name: d.name.clone(),
                location: Some(self.location(&d.file, d.name_range)),
                class_name: None,
                type_text: d.type_text.clone(),
                occurrences: occurrences(d),
            }),
            Answer::Outline => Expected::Symbols(self.declared_names(candidate.file)),
        };
        Site {
            file: self.absolute(candidate.file),
            position: candidate.at,
            expected,
        }
    }

    /// The largest file of at most `max_lines` lines, expecting its names (A2, A3, H1).
    pub fn largest_file(&self, max_lines: u32) -> Option<Site> {
        let file = self
            .files
            .iter()
            .filter(|f| f.lines <= max_lines)
            .max_by(|a, b| a.chars.cmp(&b.chars).then_with(|| b.file.cmp(&a.file)))?;
        Some(self.file_site(&file.file))
    }

    /// The smallest file that declares a type, expecting its names (A3, H2).
    pub fn smallest_class_file(&self) -> Option<Site> {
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

    /// The other first-file kinds for the startup comparison (REQ-3953):
    /// the smallest class, the first test file, and the deepest file.
    pub fn additional_first_files(&self) -> Vec<(&'static str, Site)> {
        let files = self.positions(Category::SourceFile, usize::MAX);
        let mut kinds = Vec::new();
        if let Some(site) = self.smallest_class_file() {
            kinds.push(("smallest class", site));
        }
        let relative = |s: &Site| {
            s.file
                .strip_prefix(self.root())
                .unwrap_or(&s.file)
                .to_path_buf()
        };
        if let Some(site) = files
            .iter()
            .find(|s| relative(s).components().any(|c| c.as_os_str() == "test"))
        {
            kinds.push(("test file", site.clone()));
        }
        if let Some(site) = files
            .iter()
            .max_by_key(|s| relative(s).components().count())
        {
            kinds.push(("deepest file", site.clone()));
        }
        kinds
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
    /// a constructor, an initializer block or a field's initializer, such as an anonymous or a local
    /// class's member, isn't one, because no outline lists the inside of a
    /// body.
    fn declared_names(&self, file: &str) -> Vec<String> {
        let mut in_file: Vec<_> = self
            .decls
            .iter()
            .filter(|d| d.file == file && !LOCAL_KINDS.contains(&d.kind.as_str()))
            .filter(|d| d.kind != "type_param")
            .collect();
        let mut bodies: Vec<Span> = in_file
            .iter()
            .filter(|d| ["method", "constructor", "field"].contains(&d.kind.as_str()))
            .map(|d| d.range)
            .chain(
                // Initializer blocks, which no declaration covers.
                self.blocks
                    .iter()
                    .filter(|b| b.file == file && b.kind == "block")
                    .map(|b| b.range),
            )
            .collect();
        bodies.sort_unstable();
        in_file.sort_by_key(|d| d.range);
        // Ranges nest, so a declaration is inside a body when one that starts
        // before it ends at or after its end. Fields declared together all
        // start at their shared type, and none is inside another.
        let mut bodies = bodies.into_iter().peekable();
        let mut covered = Pos(0, 0);
        let mut names = BTreeSet::new();
        for d in in_file {
            while let Some(body) = bodies.next_if(|b| b.start() < d.range.start()) {
                covered = covered.max(body.end());
            }
            if covered < d.range.end() {
                names.insert(d.name.as_str());
            }
        }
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
    pub(super) fn ref_index(&self) -> RefIndex<'_> {
        let mut index = RefIndex::default();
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
    pub(super) fn occurrences(&self, decl: &Decl, refs: &RefIndex<'_>) -> Vec<Location> {
        let mut out = vec![self.location(&decl.file, decl.name_range)];
        if let Some(found) = refs.get(&(decl.file.as_str(), decl.sym.as_str())) {
            out.extend(found.iter().map(|r| self.location(&r.file, r.range)));
        }
        out.sort();
        out.dedup();
        out
    }

    /// The candidates for references that `keep` admits. A reference whose
    /// declaration is missing from the facts, as a member javac generates, is
    /// none.
    fn ref_candidates(&self, keep: impl Fn(&Ref, Option<&Decl>) -> bool) -> Vec<Candidate<'_>> {
        let decls = self.decl_index();
        self.refs
            .iter()
            .filter_map(|r| {
                let decl = match &r.target_file {
                    Some(file) => Some(*decls.get(&(file.as_str(), r.sym.as_str()))?),
                    None => None,
                };
                keep(r, decl).then(|| Candidate {
                    file: &r.file,
                    at: r.range.start(),
                    answer: Answer::Reference(r, decl),
                })
            })
            .collect()
    }

    /// The candidates for declarations that `keep` admits, each at its name.
    fn decl_candidates(&self, keep: impl Fn(&Decl) -> bool) -> Vec<Candidate<'_>> {
        self.decls
            .iter()
            .filter(|d| keep(d))
            .map(|d| Candidate {
                file: &d.file,
                at: d.name_range.start(),
                answer: Answer::Declaration(d),
            })
            .collect()
    }

    pub(super) fn candidates(&self, category: Category) -> Vec<Candidate<'_>> {
        fn known(file: &str, at: Pos, expected: Expected) -> Candidate<'_> {
            Candidate {
                file,
                at,
                answer: Answer::Known(expected),
            }
        }
        fn label<'a>(file: &'a str, at: Pos, name: &str) -> Candidate<'a> {
            known(file, at, Expected::Label(name.to_string()))
        }
        let selects = |keep: &dyn Fn(&super::schema::Select) -> bool| -> Vec<Candidate<'_>> {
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
                    known(&s.file, s.pos, Expected::Labels(keywords))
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
                .map(|l| known(&l.file, l.range.start().shifted(1), Expected::Empty))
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
                    Some(known(&c.file, c.paren?, expected))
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
                    known(&c.file, c.args[1], expected)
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
            Category::DeclarationName => self.decl_candidates(|d| {
                TYPE_KINDS.contains(&d.kind.as_str()) || d.kind == "method" || d.kind == "field"
            }),
            Category::TopLevelType => self.decl_candidates(|d| d.top),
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
                    (!named.is_empty())
                        .then(|| known(&s.file, s.name_range.start(), Expected::Supertypes(named)))
                })
                .collect(),
            Category::SourceFile => self
                .files
                .iter()
                .map(|f| Candidate {
                    file: &f.file,
                    at: Pos(0, 0),
                    answer: Answer::Outline,
                })
                .collect(),
            Category::ImportedType => self.imported_types(),
            Category::StatementLabel => self.label_sites(),
        }
    }

    /// The `count` statement starts whose scope holds the most names, locals
    /// and fields together, most first, ties in path and position order; each
    /// expects a local, a parameter, or else a field in scope there (E16).
    pub fn largest_scopes(&self, count: usize) -> Vec<Site> {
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
}

impl<'a> Answer<'a> {
    /// The project's declaration of the symbol the candidate names.
    pub(super) fn declaration(&self) -> Option<&'a Decl> {
        match *self {
            Answer::Reference(_, decl) => decl,
            Answer::Declaration(decl) => Some(decl),
            Answer::Known(_) | Answer::Outline => None,
        }
    }
}
