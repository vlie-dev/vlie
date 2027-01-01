// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The arguments a call writes and the parameters of an overload they are
//! passed to, by their order, their names and a Kotlin lambda written after
//! the parentheses. Nothing here needs a type, so signature help matches a
//! call the same way with and without inference.

use rowan::{NodeOrToken, TextSize};
use smol_str::SmolStr;
use vlie_item_tree::{ArgumentMappingError, LastArgument, MappedParam, map_each_kotlin_argument, unfilled_parameter};
use vlie_binary_declarations::KotlinValueParam;
use vlie_parse_queries::SyntaxNode;
use vlie_syntax_kind::SyntaxKind;

/// A call's argument list, with where the cursor is in it.
pub(super) struct Arguments {
    /// The list, parentheses included.
    pub(super) node: SyntaxNode,
    /// The index of the place at the cursor in `places`.
    active: usize,
    /// What is written before, between and after the commas. An empty list
    /// has one place.
    places: Vec<Place>,
    /// Whether a Kotlin lambda is written after the parentheses.
    trailing_lambda: bool,
}

/// What is written at a place of an argument list.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Place {
    /// Nothing yet.
    Empty,
    /// An argument without a name.
    Positional,
    /// An argument that gives a name, as in Kotlin's `times = 2`.
    Named(SmolStr),
}

impl Arguments {
    /// The arguments of the innermost call whose parentheses are around
    /// `offset`. A list that isn't closed goes up to the next token that
    /// isn't an argument's.
    pub(super) fn around(root: &SyntaxNode, offset: TextSize) -> Option<Arguments> {
        // The blanks after an unclosed list aren't part of it.
        let before = vlie_parse_queries::positioning::significant_token_before(root, offset)?;
        before
            .parent_ancestors()
            .filter(|n| {
                matches!(
                    n.kind(),
                    SyntaxKind::ARG_LIST | SyntaxKind::KT_VALUE_ARG_LIST
                )
            })
            .find(|list| {
                let paren = |kind| {
                    list.children_with_tokens()
                        .filter_map(NodeOrToken::into_token)
                        .find(|t| t.kind() == kind)
                };
                paren(SyntaxKind::L_PAREN).is_some_and(|open| open.text_range().end() <= offset)
                    && paren(SyntaxKind::R_PAREN)
                        .is_none_or(|close| offset <= close.text_range().start())
            })
            .map(|list| Arguments::of(list, offset))
    }

    /// The list `node`, whose argument at `offset` is the one at the cursor.
    pub(super) fn of(node: SyntaxNode, offset: TextSize) -> Arguments {
        let mut places = vec![Place::Empty];
        let mut active = 0;
        for child in node.children_with_tokens() {
            match child {
                NodeOrToken::Token(t) if t.kind() == SyntaxKind::COMMA => {
                    places.push(Place::Empty);
                    if t.text_range().end() <= offset {
                        active += 1;
                    }
                }
                NodeOrToken::Node(n) => {
                    if let Some(last) = places.last_mut()
                        && *last == Place::Empty
                    {
                        *last = written(&n);
                    }
                }
                NodeOrToken::Token(_) => {}
            }
        }
        // Kotlin allows a comma after the last argument. With the cursor
        // behind it another argument comes.
        if node.kind() == SyntaxKind::KT_VALUE_ARG_LIST && active + 1 < places.len() {
            places.pop_if(|last| *last == Place::Empty);
        }
        let trailing_lambda = node
            .parent()
            .is_some_and(|call| with_trailing_lambda(&call).is_some());
        Arguments {
            node,
            active,
            places,
            trailing_lambda,
        }
    }

    /// The name the argument at the cursor gives.
    pub(super) fn active_name(&self) -> Option<&SmolStr> {
        match self.places.get(self.active)? {
            Place::Named(name) => Some(name),
            Place::Empty | Place::Positional => None,
        }
    }

    /// How many of the places are the call's arguments. The one place of an
    /// empty list is none.
    fn given(&self) -> usize {
        match self.places[..] {
            [Place::Empty] => 0,
            _ => self.places.len(),
        }
    }

    /// How many of the places are the call's arguments without an empty one
    /// after the last comma, where an argument is still to come.
    fn written(&self) -> usize {
        let given = self.given();
        given - usize::from(given > 0 && self.places[given - 1] == Place::Empty)
    }
}

/// What the node `argument` of an argument list writes.
fn written(argument: &SyntaxNode) -> Place {
    if let Some(name) = argument_name(argument) {
        return Place::Named(name);
    }
    let empty = argument
        .descendants_with_tokens()
        .filter_map(NodeOrToken::into_token)
        .all(|token| token.kind().is_trivia());
    if empty {
        Place::Empty
    } else {
        Place::Positional
    }
}

/// The name the argument `argument` gives, which only a Kotlin one can.
fn argument_name(argument: &SyntaxNode) -> Option<SmolStr> {
    if argument.kind() != SyntaxKind::KT_VALUE_ARG {
        return None;
    }
    let mut tokens = argument
        .descendants_with_tokens()
        .filter_map(NodeOrToken::into_token)
        .filter(|t| !t.kind().is_trivia());
    let name = tokens.next().filter(|t| t.kind() == SyntaxKind::IDENT)?;
    (tokens.next()?.kind() == SyntaxKind::EQ)
        .then(|| SmolStr::new(vlie_parse_queries::identifier_name(name.text())))
}

/// The node of the call `arguments` belongs to, the one its lowered
/// expression has as its source.
pub fn call_of(arguments: &SyntaxNode) -> Option<SyntaxNode> {
    let call = arguments.parent()?;
    match call.kind() {
        // An enum constant is a creation written as its arguments alone.
        SyntaxKind::ENUM_CONSTANT | SyntaxKind::KT_ENUM_ENTRY => Some(arguments.clone()),
        // The superclass's constructor is called by the object expression.
        SyntaxKind::KT_DELEGATION_SPECIFIER => {
            let declaration = call.parent()?.parent()?;
            Some(if declaration.kind() == SyntaxKind::KT_OBJECT_LITERAL {
                declaration
            } else {
                call
            })
        }
        _ => Some(with_trailing_lambda(&call).unwrap_or(call)),
    }
}

/// The call that passes the lambda written after `call` as an argument more,
/// with a label or annotations before the lambda or without them.
fn with_trailing_lambda(call: &SyntaxNode) -> Option<SyntaxNode> {
    let outer = call.parent().filter(|outer| {
        outer.kind() == SyntaxKind::KT_CALL_EXPR && outer.first_child().as_ref() == Some(call)
    })?;
    let lambda = outer.children().nth(1)?;
    std::iter::successors(Some(lambda), |node| {
        matches!(
            node.kind(),
            SyntaxKind::KT_LABELED_EXPR | SyntaxKind::KT_ANNOTATED_EXPR
        )
        .then(|| node.last_child())
        .flatten()
    })
    .any(|node| node.kind() == SyntaxKind::KT_LAMBDA_EXPR)
    .then_some(outer)
}

/// The parameters of an overload, as arguments are passed to them.
pub(super) struct Parameters {
    /// Each with the name an argument can give it, empty where none can: a
    /// function type takes no named arguments, a Java method only those of a
    /// Kotlin function it overrides, and a library can leave names out.
    pub(super) declared: Vec<KotlinValueParam>,
    /// Whether the last one takes a lambda.
    pub(super) lambda: Lambda,
    /// How many of the first an argument without a name can be passed to: all
    /// but for a Java annotation's elements.
    pub(super) by_position: usize,
}

/// Whether a parameter takes a lambda, as far as its type is known.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Lambda {
    /// Its type is known to be no function's.
    Refused,
    /// Its type isn't resolved.
    Unknown,
    /// Its type takes a function.
    Taken,
}

/// How much of an overload's parameters a call's arguments give.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Filled {
    /// Not each that needs an argument.
    Partly,
    /// Each that needs one, and others are left to their defaults.
    Required,
    /// All, or all but the one that takes any number of arguments.
    All,
}

impl Parameters {
    /// The parameters `declared`, the last of which takes a lambda as `lambda`
    /// tells, each for an argument with or without a name.
    pub(super) fn new(declared: Vec<KotlinValueParam>, lambda: Lambda) -> Parameters {
        Parameters {
            by_position: declared.len(),
            declared,
            lambda,
        }
    }

    /// Where the first `count` places of the list are passed to, and after
    /// them the lambda behind the parentheses.
    fn map(
        &self,
        arguments: &Arguments,
        count: usize,
    ) -> Vec<Result<MappedParam, ArgumentMappingError>> {
        let mut names: Vec<Option<SmolStr>> = arguments.places[..count]
            .iter()
            .map(|place| match place {
                Place::Named(name) => Some(name.clone()),
                Place::Empty | Place::Positional => None,
            })
            .collect();
        let last_argument = if arguments.trailing_lambda {
            names.push(None);
            LastArgument::ToLastParameter
        } else {
            LastArgument::InOrder
        };
        let mut mapping =
            map_each_kotlin_argument(&self.declared, names.len(), &names, last_argument);
        for (arg_index, (slot, name)) in mapping.iter_mut().zip(&names).enumerate() {
            let refused = name.is_none()
                && slot
                    .as_ref()
                    .is_ok_and(|slot| slot.index() >= self.by_position);
            if refused {
                *slot = Err(ArgumentMappingError::TooManyArguments { arg_index });
            }
        }
        mapping
    }

    /// How much the first `count` places of the list and the lambda after it
    /// give, or `None` where one of them has no parameter.
    fn filled(&self, arguments: &Arguments, count: usize) -> Option<Filled> {
        let mapping: Vec<MappedParam> = self
            .map(arguments, count)
            .into_iter()
            .collect::<Result<_, _>>()
            .ok()?;
        let all = self.declared.iter().enumerate().all(|(index, param)| {
            param.is_vararg || mapping.iter().any(|slot| slot.index() == index)
        });
        Some(if all {
            Filled::All
        } else if unfilled_parameter(&self.declared, &mapping).is_none() {
            Filled::Required
        } else {
            Filled::Partly
        })
    }

    /// The index of the one the argument at the cursor is passed to, or
    /// `None` where none takes it. The lambda after the parentheses has the
    /// last one, so an argument in them without a name doesn't.
    pub(super) fn active(&self, arguments: &Arguments) -> Option<usize> {
        let count = arguments.given().max(1);
        let slot = self
            .map(arguments, count)
            .into_iter()
            .nth(arguments.active)?
            .ok()?;
        let index = slot.index();
        let is_lambda = arguments.trailing_lambda
            && arguments.active_name().is_none()
            && index + 1 == self.declared.len()
            && !slot.is_vararg();
        (!is_lambda).then_some(index)
    }

    /// The one that takes any number of arguments.
    pub(super) fn vararg(&self) -> Option<usize> {
        self.declared.iter().position(|param| param.is_vararg)
    }
}

/// The overload of `overloads` that the call means, `chosen` the one inference
/// chose (REQ-1369, REQ-8777): one with a parameter for each argument, the one
/// still to come after the last comma too, or else for each written one.
/// `chosen` comes first among them unless it takes no lambda and one follows
/// the parentheses, which is an error inference found. Then comes the first
/// that takes that lambda and has the most parameters given. Where none takes
/// the arguments it is the first with the parameter that the argument at the
/// cursor names.
pub(super) fn active_overload(
    overloads: &[Parameters],
    arguments: &Arguments,
    chosen: Option<usize>,
) -> usize {
    let taking = |count| {
        let mut best = None;
        for (index, parameters) in overloads.iter().enumerate() {
            let Some(filled) = parameters.filled(arguments, count) else {
                continue;
            };
            let lambda = arguments.trailing_lambda.then_some(parameters.lambda);
            if chosen == Some(index) && lambda != Some(Lambda::Refused) {
                return chosen;
            }
            let fit = (lambda, filled);
            if best.is_none_or(|(_, other)| fit > other) {
                best = Some((index, fit));
            }
        }
        best.map(|(index, _)| index)
    };
    taking(arguments.given())
        .or_else(|| taking(arguments.written()))
        .or_else(|| {
            let name = arguments.active_name()?;
            overloads
                .iter()
                .position(|p| p.declared.iter().any(|own| own.name == *name))
        })
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use vlie_core::Language::{self, Java, Kotlin};
    use vlie_salsa::AvailabilityLevel::{self, FullSemantic, FullyParsed};
    use vlie_salsa::TestDb;

    use super::super::signature_help;

    /// The labels, the active signature and the active parameter at the `|`
    /// of `text`.
    fn shown(
        text: &str,
        language: Language,
        level: AvailabilityLevel,
    ) -> Option<(Vec<String>, usize, Option<usize>)> {
        let at = u32::try_from(text.find('|').unwrap()).unwrap();
        let mut db = TestDb::at_availability(level);
        let file = db.add_file_lang(&text.replacen('|', "", 1), language).0;
        db.seal_workspace();
        let help = signature_help(db.db(), file, at.into())?;
        let active = help.signatures[help.active_signature].active_parameter;
        let labels = help.signatures.into_iter().map(|s| s.label).collect();
        Some((labels, help.active_signature, active))
    }

    /// Checks the active overload's label and the active parameter at each
    /// `|`, before inference and with it.
    #[track_caller]
    fn check(language: Language, cases: &[(&str, &str, usize)]) {
        for level in [FullyParsed, FullSemantic] {
            for (text, label, parameter) in cases {
                let found = shown(text, language, level);
                let active = found.as_ref().map(|(labels, signature, parameter)| {
                    (labels[*signature].as_str(), *parameter)
                });
                assert_eq!(
                    active,
                    Some((*label, Some(*parameter))),
                    "{level:?} {text}: {found:?}"
                );
            }
        }
    }

    /// REQ-1370: a list still without its `)` holds the cursor after a
    /// nested call, and after blanks that the tree puts outside the list.
    #[test]
    fn an_unclosed_list_holds_the_cursor() {
        check(
            Java,
            &[
                (
                    "class A { int in(int a) { return a; } void out(int a, int b) { out(in(1)|",
                    "out(int a, int b)",
                    0,
                ),
                (
                    "class A { void g(int a, int b) { g(1, |\n } }",
                    "g(int a, int b)",
                    1,
                ),
                (
                    "class A { void g(int a, int b) { g(1,\n    |\n } }",
                    "g(int a, int b)",
                    1,
                ),
            ],
        );
        check(
            Kotlin,
            &[
                (
                    "fun inner(a: Int) = a\nfun outer(a: Int, b: Int) = 1\nval x = outer(inner(1)|",
                    "outer(a: Int, b: Int)",
                    0,
                ),
                (
                    "fun g(a: Int, b: Int) {\n    g(1, |\n}",
                    "g(a: Int, b: Int)",
                    1,
                ),
            ],
        );
    }

    /// REQ-8777: every positional argument from a Kotlin `vararg` on is its
    /// own, whichever parameter follows it.
    #[test]
    fn a_vararg_before_the_last_parameter_takes_the_arguments_after_it() {
        let declared = "fun v(vararg xs: Int, name: String) {}\n";
        let label = "v(vararg xs: Int, name: String)";
        check(
            Kotlin,
            &[
                (
                    &format!("{declared}fun f() {{ v(1, 2, |3, name = \"\") }}"),
                    label,
                    0,
                ),
                (
                    &format!("{declared}fun f() {{ v(1, 2, name = |\"\") }}"),
                    label,
                    1,
                ),
            ],
        );
    }

    /// REQ-1369: every argument from a last parameter that takes any number on
    /// belongs to it, before inference too.
    #[test]
    fn a_last_variadic_parameter_is_known_before_inference() {
        for (language, text) in [
            (
                Java,
                "class A { void v(String s, int... xs) { v(\"\", 1, 2, |3); } }",
            ),
            (
                Kotlin,
                "fun v(s: String, vararg xs: Int) { v(\"\", 1, 2, |3) }",
            ),
        ] {
            let at = u32::try_from(text.find('|').unwrap()).unwrap();
            let mut db = TestDb::at_availability(FullyParsed);
            let file = db.add_file_lang(&text.replacen('|', "", 1), language).0;
            db.seal_workspace();
            for level in [FullyParsed, FullSemantic] {
                db.set_availability(level);
                let help = signature_help(db.db(), file, at.into()).unwrap();
                assert!(help.signatures[0].variadic, "{level:?} {text}");
                assert_eq!(
                    help.signatures[0].active_parameter,
                    Some(1),
                    "{level:?} {text}"
                );
            }
        }
    }

    /// REQ-8777: an overload without the parameter an argument names isn't
    /// the active one, and a name in backticks is the name inside them.
    #[test]
    fn a_named_argument_selects_the_overload_that_has_it() {
        let declared = "fun g(a: Int) {}\nfun g(b: String, c: Int) {}\n\
                        fun q(`in`: Int, `my name`: Int) {}\n";
        check(
            Kotlin,
            &[
                (
                    &format!("{declared}fun f() {{ g(b = |\"\") }}"),
                    "g(b: String, c: Int)",
                    0,
                ),
                (
                    &format!("{declared}fun f() {{ g(c = 1, b = |\"\") }}"),
                    "g(b: String, c: Int)",
                    0,
                ),
                (
                    &format!("{declared}fun f() {{ q(`my name` = |1, `in` = 2) }}"),
                    "q(`in`: Int, `my name`: Int)",
                    1,
                ),
            ],
        );
    }

    /// REQ-1369: a Kotlin lambda after the parentheses, a labeled or an
    /// annotated one too, is the argument of the last parameter, and the
    /// cursor before it is at another one or at none.
    #[test]
    fn a_trailing_lambda_takes_the_last_parameter() {
        let declared = "fun r(a: Int) {}\nfun r(a: Int, block: () -> Unit) {}\n\
                        fun only(block: () -> Unit) {}\n";
        let label = "r(a: Int, block: () -> Unit)";
        check(
            Kotlin,
            &[
                (&format!("{declared}fun f() {{ r(|) {{}} }}"), label, 0),
                (
                    &format!("{declared}fun f() {{ r(|missing) {{}} }}"),
                    label,
                    0,
                ),
                (&format!("{declared}fun f() {{ r(|1) x@{{}} }}"), label, 0),
                (
                    &format!("{declared}fun f() {{ r(|1) @Suppress(\"x\") {{}} }}"),
                    label,
                    0,
                ),
            ],
        );
        for level in [FullyParsed, FullSemantic] {
            let found = shown(
                &format!("{declared}fun f() {{ only(|) {{}} }}"),
                Kotlin,
                level,
            );
            assert_eq!(
                found,
                Some((vec!["only(block: () -> Unit)".to_owned()], 0, None))
            );
        }
    }

    /// REQ-1369: an enum constant's arguments and those an object expression
    /// passes to its superclass are a constructor's, and an unfinished
    /// `this(` or `super(` lists the constructors it can mean.
    #[test]
    fn a_call_of_a_constructor_without_its_name_lists_the_constructors() {
        for (language, text, label) in [
            (
                Java,
                "enum E { X(1, |2); E(int a, int b) {} }",
                "E(int a, int b)",
            ),
            (
                Kotlin,
                "enum class E(a: Int, b: Int) { X(1, |2) }",
                "E(a: Int, b: Int)",
            ),
            (
                Kotlin,
                "open class B(a: Int, b: Int)\nfun f() = object : B(1, |2) {}",
                "B(a: Int, b: Int)",
            ),
            (
                Java,
                "class A { A() { this(1, |); } A(int a, int b) {} }",
                "A(int a, int b)",
            ),
            (
                Java,
                "class S {} class B<T> { B(T a, int b) {} }\n\
                 class A extends B<S> { A() { super(null, |); } }",
                "B(S a, int b)",
            ),
            (
                Kotlin,
                "annotation class An(val a: Int, val b: Int)\n@An(1, |2) class C",
                "An(a: Int, b: Int)",
            ),
        ] {
            let found = shown(text, language, FullSemantic);
            let active = found
                .as_ref()
                .map(|(labels, at, parameter)| (labels[*at].as_str(), *parameter));
            assert_eq!(active, Some((label, Some(1))), "{text}: {found:?}");
        }
    }
}
