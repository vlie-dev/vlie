// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// NOTE: This file exceeds the repo's 800-line split guideline (see
// project/requirements/REQ-3502-file-size-target.md). It is one
// `pub enum` definition; Rust has no way to split a single enum's variant list across
// files without an include!/macro trick, so it is intentionally left whole, the same
// way generated files are exempted.

/// Declares `SyntaxKind` and writes `SyntaxKind::from_raw` from the same variant
/// list, so the conversion from a raw `u16` can never miss a variant or accept a
/// gap between the hex-aligned ranges.
macro_rules! syntax_kinds {
    (
        $(#[$enum_meta:meta])*
        pub enum SyntaxKind {
            $( $(#[$meta:meta])* $variant:ident = $value:literal, )*
        }
    ) => {
        $(#[$enum_meta])*
        pub enum SyntaxKind {
            $( $(#[$meta])* $variant = $value, )*
        }

        impl SyntaxKind {
            /// The kind whose discriminant is `raw`, or `None` when no variant
            /// has that value.
            pub const fn from_raw(raw: u16) -> Option<SyntaxKind> {
                match raw {
                    $( $value => Some(SyntaxKind::$variant), )*
                    _ => None,
                }
            }

            /// Returns the canonical event-stream spelling of this kind.
            pub const fn name(self) -> &'static str {
                match self {
                    $( Self::$variant => stringify!($variant), )*
                }
            }

            /// Resolves an exact, case-sensitive variant name.
            pub fn from_name(name: &str) -> Option<Self> {
                match name {
                    $( stringify!($variant) => Some(Self::$variant), )*
                    _ => None,
                }
            }
        }
    };
}

syntax_kinds! {
/// Classifies every token and composite CST node across all supported languages.
///
/// Layout uses hex-aligned 0x100 blocks:
/// - `0x0000–0x00FF`: Trivia, special, meta tokens
/// - `0x0100–0x01FF`: Literals
/// - `0x0200–0x02FF`: Identifiers, delimiters, structural
/// - `0x0300–0x03FF`: Operators (shared across languages)
/// - `0x0400–0x04FF`: Java keywords
/// - `0x0500–0x05FF`: Kotlin keywords
/// - `0x0600–0x06FF`: Scala keywords
/// - `0x0700–0x07FF`: Groovy keywords
/// - `0x0800–0x08FF`: Clojure special tokens
/// - `0x1000–0x1FFF`: Java composite nodes (parser)
/// - `0x2000–0x2FFF`: Kotlin composite nodes
/// - `0x3000–0x3FFF`: Scala composite nodes
/// - `0x4000–0x4FFF`: Groovy composite nodes
/// - `0x5000–0x5FFF`: Clojure composite nodes
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u16)]
#[expect(
    non_camel_case_types,
    reason = "syntax kinds use the SCREAMING_SNAKE_CASE convention of rowan grammars"
)]
pub enum SyntaxKind {
    // =========================================================================
    // 0x0000–0x00FF: Trivia, special, meta tokens
    // =========================================================================
    /// Horizontal whitespace (spaces, tabs).
    WHITESPACE = 0x0000,
    /// Line break: `\n`, `\r\n`, or `\r`.
    NEWLINE = 0x0001,
    /// Line comment (`//` to end of line, excluding trailing newline).
    LINE_COMMENT = 0x0002,
    /// Block comment (`/* ... */`).
    BLOCK_COMMENT = 0x0003,
    /// Documentation comment (`/** ... */`).
    DOC_COMMENT = 0x0004,
    /// Byte Order Mark (U+FEFF) at file start.
    BOM = 0x0005,
    /// Shebang line (`#!...`) — Kotlin, Groovy.
    SHEBANG = 0x0006,
    /// End of file marker.
    EOF = 0x0007,
    /// Invalid/unknown character (never panic; always advance).
    ERROR = 0x0008,
    /// Zero-length synthetic: indentation increase (Scala 3).
    INDENT = 0x0020,
    /// Zero-length synthetic: indentation decrease (Scala 3).
    OUTDENT = 0x0021,
    /// Zero-length synthetic: significant newline (Groovy statement separator).
    SIGNIFICANT_NEWLINE = 0x0022,
    /// Opaque placeholder for a brace-delimited block body in diet parse mode.
    /// Wraps all tokens between `{` and `}` inclusive with no child nodes.
    /// Synthetic parser artifact — no ungrammar rule / typed AST node, like `ERROR`.
    BLOCK_STUB = 0x0023,
    /// Opaque placeholder for a Kotlin expression body (`fun foo() = expr`) in diet parse mode.
    /// Wraps all tokens from `=` to the expression boundary.
    /// Synthetic parser artifact — no ungrammar rule / typed AST node, like `ERROR`.
    EXPRESSION_BODY_STUB = 0x0024,

    // =========================================================================
    // 0x0100–0x01FF: Literals
    // =========================================================================
    /// Integer literal (`42`, `0xFF`, `0b1010`, `0o77`).
    INT_LITERAL = 0x0100,
    /// Long integer literal (`42L`).
    LONG_LITERAL = 0x0101,
    /// Float literal (`1.0f`).
    FLOAT_LITERAL = 0x0102,
    /// Double literal (`1.0`, `1.0d`).
    DOUBLE_LITERAL = 0x0103,
    /// BigInteger literal (`42N` — Clojure).
    BIG_INT_LITERAL = 0x0104,
    /// BigDecimal literal (`3.14M` — Clojure).
    BIG_DEC_LITERAL = 0x0105,
    /// Ratio literal (`22/7` — Clojure).
    RATIO_LITERAL = 0x0106,
    /// Character literal (`'a'`).
    CHAR_LITERAL = 0x0107,
    /// String literal (`"hello"`).
    STRING_LITERAL = 0x0108,
    /// Text block (`"""..."""` — Java, Kotlin, Scala, Groovy).
    TEXT_BLOCK = 0x0109,
    /// Regex literal (`/pattern/` — Groovy, `#"pattern"` — Clojure).
    REGEX_LITERAL = 0x010A,
    /// Boolean literal (`true`, `false`).
    BOOL_LITERAL = 0x010B,
    /// Null literal (`null`, `nil`).
    NULL_LITERAL = 0x010C,
    /// Start of a string template (`"text...` before first interpolation).
    STRING_TEMPLATE_START = 0x010D,
    /// Middle part of a string template (between interpolations).
    STRING_TEMPLATE_PART = 0x010E,
    /// End of a string template (`...text"` after last interpolation).
    STRING_TEMPLATE_END = 0x010F,
    /// String interpolation reference (`$name`).
    STRING_REF = 0x0110,
    /// Template entry start (`${`).
    TEMPLATE_ENTRY_START = 0x0111,
    /// Template entry end (`}` closing a `${`).
    TEMPLATE_ENTRY_END = 0x0112,
    /// Multi-dollar interpolation prefix (`$$`, `$$$`, etc.).
    INTERPOLATION_PREFIX = 0x0115,
    /// Clojure symbol literal.
    SYMBOL_LIT = 0x0113,
    /// Clojure keyword literal (`:foo`, `::foo`).
    KEYWORD_LIT = 0x0114,
    /// Kotlin unsigned integer literal without a long marker (`42u`, `0xFFU`).
    UINT_LITERAL = 0x0116,
    /// Kotlin unsigned long literal (`42uL`, `0xFFUL`).
    ULONG_LITERAL = 0x0117,

    // =========================================================================
    // 0x0200–0x02FF: Identifiers, delimiters, structural
    // =========================================================================
    /// Identifier.
    IDENT = 0x0200,
    /// `(`
    L_PAREN = 0x0201,
    /// `)`
    R_PAREN = 0x0202,
    /// `[`
    L_BRACKET = 0x0203,
    /// `]`
    R_BRACKET = 0x0204,
    /// `{`
    L_BRACE = 0x0205,
    /// `}`
    R_BRACE = 0x0206,
    /// `,`
    COMMA = 0x0207,
    /// `;`
    SEMICOLON = 0x0208,
    /// `.`
    DOT = 0x0209,
    /// `@`
    AT = 0x020A,
    /// `;;` (Kotlin/Wasm)
    DOUBLE_SEMICOLON = 0x023F,
    /// `#`
    HASH = 0x020B,
    /// `:`
    COLON = 0x020C,
    /// `::`
    COLON_COLON = 0x020D,
    /// `?`
    QUESTION = 0x020E,

    // =========================================================================
    // 0x0300–0x03FF: Operators (shared across languages)
    // =========================================================================
    /// `+`
    PLUS = 0x0300,
    /// `-`
    MINUS = 0x0301,
    /// `*`
    STAR = 0x0302,
    /// `/`
    SLASH = 0x0303,
    /// `%`
    PERCENT = 0x0304,
    /// `&`
    AMP = 0x0305,
    /// `|`
    PIPE = 0x0306,
    /// `^`
    CARET = 0x0307,
    /// `~`
    TILDE = 0x0308,
    /// `!`
    BANG = 0x0309,
    /// `=`
    EQ = 0x030A,
    /// `<`
    LT = 0x030B,
    /// `>`
    GT = 0x030C,
    /// `++`
    PLUS_PLUS = 0x030D,
    /// `--`
    MINUS_MINUS = 0x030E,
    /// `&&`
    AMP_AMP = 0x030F,
    /// `||`
    PIPE_PIPE = 0x0310,
    /// `==`
    EQ_EQ = 0x0311,
    /// `!=`
    BANG_EQ = 0x0312,
    /// `<=`
    LT_EQ = 0x0313,
    /// `>=`
    GT_EQ = 0x0314,
    /// `<<`
    LT_LT = 0x0315,
    /// `>>`
    GT_GT = 0x0316,
    /// `>>>` (Java unsigned right shift)
    GT_GT_GT = 0x0317,
    /// `+=`
    PLUS_EQ = 0x0318,
    /// `-=`
    MINUS_EQ = 0x0319,
    /// `*=`
    STAR_EQ = 0x031A,
    /// `/=`
    SLASH_EQ = 0x031B,
    /// `%=`
    PERCENT_EQ = 0x031C,
    /// `&=`
    AMP_EQ = 0x031D,
    /// `|=`
    PIPE_EQ = 0x031E,
    /// `^=`
    CARET_EQ = 0x031F,
    /// `<<=`
    LT_LT_EQ = 0x0320,
    /// `>>=`
    GT_GT_EQ = 0x0321,
    /// `>>>=`
    GT_GT_GT_EQ = 0x0322,
    /// `->`
    ARROW = 0x0323,
    /// `=>`
    FAT_ARROW = 0x0324,
    /// `<-`
    LEFT_ARROW = 0x0325,
    // 0x0326 reserved (was DOT_DOT — removed; the Kotlin lexer emits RANGE for `..`).
    // 0x0327 reserved (was DOT_DOT_LT — removed; the lexer emits RANGE_UNTIL for `..<`).
    // 0x0328 reserved (was QUESTION_DOT — removed; the lexer emits SAFE_DOT for `?.`).
    /// `!!` (non-null assertion — Kotlin)
    BANG_BANG = 0x0329,
    /// `?:` (Elvis — Kotlin, Groovy)
    ELVIS = 0x032A,
    /// `===` (identity equality — Kotlin)
    EQ_EQ_EQ = 0x032B,
    /// `!==` (identity inequality — Kotlin)
    BANG_EQ_EQ = 0x032C,
    /// `<=>` (spaceship — Groovy)
    SPACESHIP = 0x032D,
    /// `*.` (spread-dot — Groovy)
    SPREAD_DOT = 0x032E,
    /// `.&` (method pointer — Groovy)
    METHOD_PTR = 0x032F,
    /// `=~` (regex find — Groovy)
    FIND = 0x0330,
    /// `==~` (regex match — Groovy)
    MATCH = 0x0331,
    /// `**` (power — Groovy)
    POWER = 0x0332,
    /// `?=` (Elvis assignment — Groovy)
    QUESTION_EQ = 0x0333,
    /// `?[` (safe index — Groovy)
    QUESTION_BRACKET = 0x0334,
    /// `**=` (power assignment — Groovy)
    POWER_EQ = 0x0335,
    /// `<:` (upper bound — Scala)
    LT_COLON = 0x0336,
    /// `>:` (lower bound — Scala)
    GT_COLON = 0x0337,
    /// `?.` (safe call — Kotlin)
    SAFE_DOT = 0x0338,
    /// `..` (range — Kotlin)
    RANGE = 0x0339,
    /// `..<` (range until — Kotlin)
    RANGE_UNTIL = 0x033A,
    /// `...` (reserved/ellipsis — Kotlin)
    ELLIPSIS = 0x033B,

    // =========================================================================
    // Clojure reader macro dispatch tokens (0x0280–0x029F)
    // These are in the 0x0200 block since they're structural/delimiter-like.
    // =========================================================================
    /// `'` (quote — Clojure)
    QUOTE = 0x0280,
    /// `` ` `` (syntax-quote — Clojure)
    SYNTAX_QUOTE = 0x0281,
    /// `~` (unquote — Clojure)
    UNQUOTE = 0x0282,
    /// `~@` (unquote-splice — Clojure)
    UNQUOTE_SPLICE = 0x0283,
    /// `@` (deref — Clojure)
    DEREF = 0x0284,
    /// `^` (metadata — Clojure)
    META = 0x0285,
    /// `#(` (anonymous fn — Clojure)
    FN_START = 0x0286,
    /// `#'` (var quote — Clojure)
    VAR_QUOTE = 0x0287,
    /// `#{` (set literal — Clojure)
    SET_START = 0x0288,
    /// `#_` (discard — Clojure)
    DISCARD = 0x0289,
    /// `#:` (namespace map prefix — Clojure)
    NS_MAP_PREFIX = 0x028A,
    /// `#?` (reader conditional — Clojure)
    READER_CONDITIONAL = 0x028B,
    /// `#?@` (reader conditional splice — Clojure)
    READER_CONDITIONAL_SPLICE = 0x028C,

    // =========================================================================
    // 0x0400–0x04FF: Java keywords
    // =========================================================================
    /// `abstract`
    ABSTRACT_KW = 0x0400,
    /// `assert`
    ASSERT_KW = 0x0401,
    /// `boolean`
    BOOLEAN_KW = 0x0402,
    /// `break`
    BREAK_KW = 0x0403,
    /// `byte`
    BYTE_KW = 0x0404,
    /// `case`
    CASE_KW = 0x0405,
    /// `catch`
    CATCH_KW = 0x0406,
    /// `char`
    CHAR_KW = 0x0407,
    /// `class`
    CLASS_KW = 0x0408,
    /// `const`
    CONST_KW = 0x0409,
    /// `continue`
    CONTINUE_KW = 0x040A,
    /// `default`
    DEFAULT_KW = 0x040B,
    /// `do`
    DO_KW = 0x040C,
    /// `double`
    DOUBLE_KW = 0x040D,
    /// `else`
    ELSE_KW = 0x040E,
    /// `enum`
    ENUM_KW = 0x040F,
    /// `extends`
    EXTENDS_KW = 0x0410,
    /// `final`
    FINAL_KW = 0x0411,
    /// `finally`
    FINALLY_KW = 0x0412,
    /// `float`
    FLOAT_KW = 0x0413,
    /// `for`
    FOR_KW = 0x0414,
    /// `goto`
    GOTO_KW = 0x0415,
    /// `if`
    IF_KW = 0x0416,
    /// `implements`
    IMPLEMENTS_KW = 0x0417,
    /// `import`
    IMPORT_KW = 0x0418,
    /// `instanceof`
    INSTANCEOF_KW = 0x0419,
    /// `int`
    INT_KW = 0x041A,
    /// `interface`
    INTERFACE_KW = 0x041B,
    /// `long`
    LONG_KW = 0x041C,
    /// `native`
    NATIVE_KW = 0x041D,
    /// `new`
    NEW_KW = 0x041E,
    /// `package`
    PACKAGE_KW = 0x041F,
    /// `private`
    PRIVATE_KW = 0x0420,
    /// `protected`
    PROTECTED_KW = 0x0421,
    /// `public`
    PUBLIC_KW = 0x0422,
    /// `return`
    RETURN_KW = 0x0423,
    /// `short`
    SHORT_KW = 0x0424,
    /// `static`
    STATIC_KW = 0x0425,
    /// `strictfp`
    STRICTFP_KW = 0x0426,
    /// `super`
    SUPER_KW = 0x0427,
    /// `switch`
    SWITCH_KW = 0x0428,
    /// `synchronized`
    SYNCHRONIZED_KW = 0x0429,
    /// `this`
    THIS_KW = 0x042A,
    /// `throw`
    THROW_KW = 0x042B,
    /// `throws`
    THROWS_KW = 0x042C,
    /// `transient`
    TRANSIENT_KW = 0x042D,
    /// `try`
    TRY_KW = 0x042E,
    /// `void`
    VOID_KW = 0x042F,
    /// `volatile`
    VOLATILE_KW = 0x0430,
    /// `while`
    WHILE_KW = 0x0431,

    // =========================================================================
    // 0x0500–0x05FF: Kotlin keywords (hard keywords only)
    // =========================================================================
    /// `as`
    KT_AS_KW = 0x0500,
    /// `break`
    KT_BREAK_KW = 0x0501,
    /// `class`
    KT_CLASS_KW = 0x0502,
    /// `continue`
    KT_CONTINUE_KW = 0x0503,
    /// `do`
    KT_DO_KW = 0x0504,
    /// `else`
    KT_ELSE_KW = 0x0505,
    /// `false`
    KT_FALSE_KW = 0x0506,
    /// `for`
    KT_FOR_KW = 0x0507,
    /// `fun`
    KT_FUN_KW = 0x0508,
    /// `if`
    KT_IF_KW = 0x0509,
    /// `in`
    KT_IN_KW = 0x050A,
    /// `interface`
    KT_INTERFACE_KW = 0x050B,
    /// `is`
    KT_IS_KW = 0x050C,
    /// `null`
    KT_NULL_KW = 0x050D,
    /// `object`
    KT_OBJECT_KW = 0x050E,
    /// `package`
    KT_PACKAGE_KW = 0x050F,
    /// `return`
    KT_RETURN_KW = 0x0510,
    /// `super`
    KT_SUPER_KW = 0x0511,
    /// `this`
    KT_THIS_KW = 0x0512,
    /// `throw`
    KT_THROW_KW = 0x0513,
    /// `true`
    KT_TRUE_KW = 0x0514,
    /// `try`
    KT_TRY_KW = 0x0515,
    /// `typealias`
    KT_TYPEALIAS_KW = 0x0516,
    /// `typeof`
    KT_TYPEOF_KW = 0x0517,
    /// `val`
    KT_VAL_KW = 0x0518,
    /// `var`
    KT_VAR_KW = 0x0519,
    /// `when`
    KT_WHEN_KW = 0x051A,
    /// `while`
    KT_WHILE_KW = 0x051B,
    /// `as?` (safe cast)
    KT_AS_SAFE_KW = 0x051C,

    // =========================================================================
    // 0x0600–0x06FF: Scala keywords
    // =========================================================================
    /// `abstract`
    SC_ABSTRACT_KW = 0x0600,
    /// `case`
    SC_CASE_KW = 0x0601,
    /// `catch`
    SC_CATCH_KW = 0x0602,
    /// `class`
    SC_CLASS_KW = 0x0603,
    /// `def`
    SC_DEF_KW = 0x0604,
    /// `do`
    SC_DO_KW = 0x0605,
    /// `else`
    SC_ELSE_KW = 0x0606,
    /// `enum`
    SC_ENUM_KW = 0x0607,
    /// `export`
    SC_EXPORT_KW = 0x0608,
    /// `extends`
    SC_EXTENDS_KW = 0x0609,
    /// `false`
    SC_FALSE_KW = 0x060A,
    /// `final`
    SC_FINAL_KW = 0x060B,
    /// `finally`
    SC_FINALLY_KW = 0x060C,
    /// `for`
    SC_FOR_KW = 0x060D,
    /// `forSome`
    SC_FORSOME_KW = 0x060E,
    /// `given`
    SC_GIVEN_KW = 0x060F,
    /// `if`
    SC_IF_KW = 0x0610,
    /// `implicit`
    SC_IMPLICIT_KW = 0x0611,
    /// `import`
    SC_IMPORT_KW = 0x0612,
    /// `lazy`
    SC_LAZY_KW = 0x0613,
    /// `match`
    SC_MATCH_KW = 0x0614,
    /// `new`
    SC_NEW_KW = 0x0615,
    /// `null`
    SC_NULL_KW = 0x0616,
    /// `object`
    SC_OBJECT_KW = 0x0617,
    /// `override`
    SC_OVERRIDE_KW = 0x0618,
    /// `package`
    SC_PACKAGE_KW = 0x0619,
    /// `private`
    SC_PRIVATE_KW = 0x061A,
    /// `protected`
    SC_PROTECTED_KW = 0x061B,
    /// `return`
    SC_RETURN_KW = 0x061C,
    /// `sealed`
    SC_SEALED_KW = 0x061D,
    /// `super`
    SC_SUPER_KW = 0x061E,
    /// `then`
    SC_THEN_KW = 0x061F,
    /// `this`
    SC_THIS_KW = 0x0620,
    /// `throw`
    SC_THROW_KW = 0x0621,
    /// `trait`
    SC_TRAIT_KW = 0x0622,
    /// `true`
    SC_TRUE_KW = 0x0623,
    /// `try`
    SC_TRY_KW = 0x0624,
    /// `type`
    SC_TYPE_KW = 0x0625,
    /// `using`
    SC_USING_KW = 0x0626,
    /// `val`
    SC_VAL_KW = 0x0627,
    /// `var`
    SC_VAR_KW = 0x0628,
    /// `while`
    SC_WHILE_KW = 0x0629,
    /// `with`
    SC_WITH_KW = 0x062A,
    /// `yield`
    SC_YIELD_KW = 0x062B,

    // =========================================================================
    // 0x0700–0x07FF: Groovy keywords
    // =========================================================================
    /// `as`
    GR_AS_KW = 0x0700,
    /// `assert`
    GR_ASSERT_KW = 0x0701,
    /// `break`
    GR_BREAK_KW = 0x0702,
    /// `case`
    GR_CASE_KW = 0x0703,
    /// `catch`
    GR_CATCH_KW = 0x0704,
    /// `class`
    GR_CLASS_KW = 0x0705,
    /// `const`
    GR_CONST_KW = 0x0706,
    /// `continue`
    GR_CONTINUE_KW = 0x0707,
    /// `def`
    GR_DEF_KW = 0x0708,
    /// `default`
    GR_DEFAULT_KW = 0x0709,
    /// `do`
    GR_DO_KW = 0x070A,
    /// `else`
    GR_ELSE_KW = 0x070B,
    /// `enum`
    GR_ENUM_KW = 0x070C,
    /// `extends`
    GR_EXTENDS_KW = 0x070D,
    /// `final`
    GR_FINAL_KW = 0x070E,
    /// `finally`
    GR_FINALLY_KW = 0x070F,
    /// `for`
    GR_FOR_KW = 0x0710,
    /// `goto`
    GR_GOTO_KW = 0x0711,
    /// `if`
    GR_IF_KW = 0x0712,
    /// `implements`
    GR_IMPLEMENTS_KW = 0x0713,
    /// `import`
    GR_IMPORT_KW = 0x0714,
    /// `in`
    GR_IN_KW = 0x0715,
    /// `instanceof`
    GR_INSTANCEOF_KW = 0x0716,
    /// `interface`
    GR_INTERFACE_KW = 0x0717,
    /// `native`
    GR_NATIVE_KW = 0x0718,
    /// `new`
    GR_NEW_KW = 0x0719,
    /// `package`
    GR_PACKAGE_KW = 0x071A,
    /// `return`
    GR_RETURN_KW = 0x071B,
    /// `static`
    GR_STATIC_KW = 0x071C,
    /// `strictfp`
    GR_STRICTFP_KW = 0x071D,
    /// `super`
    GR_SUPER_KW = 0x071E,
    /// `switch`
    GR_SWITCH_KW = 0x071F,
    /// `synchronized`
    GR_SYNCHRONIZED_KW = 0x0720,
    /// `this`
    GR_THIS_KW = 0x0721,
    /// `throw`
    GR_THROW_KW = 0x0722,
    /// `throws`
    GR_THROWS_KW = 0x0723,
    /// `trait`
    GR_TRAIT_KW = 0x0724,
    /// `transient`
    GR_TRANSIENT_KW = 0x0725,
    /// `try`
    GR_TRY_KW = 0x0726,
    /// `var`
    GR_VAR_KW = 0x0727,
    /// `volatile`
    GR_VOLATILE_KW = 0x0728,
    /// `while`
    GR_WHILE_KW = 0x0729,
    // =========================================================================
    // 0x0800–0x08FF: Clojure special tokens
    // =========================================================================
    // Clojure has no keywords — SYMBOL_LIT and KEYWORD_LIT are in literals block.
    // This block is reserved for future Clojure-specific tokens if needed.

    // =========================================================================
    // 0x1000–0x1FFF: Java composite nodes
    // =========================================================================

    // --- 0x1000: Top-level ---
    /// Java source file (compilation unit).
    SOURCE_FILE = 0x1000,
    /// `package` declaration.
    PACKAGE_DECL = 0x1001,
    /// `import` declaration.
    IMPORT_DECL = 0x1002,
    /// `import module M;` declaration (JEP 511, Java 25+).
    IMPORT_MODULE_DECL = 0x1003,

    // --- 0x1010: Declarations ---
    /// Class declaration.
    CLASS_DECL = 0x1010,
    /// Interface declaration.
    INTERFACE_DECL = 0x1011,
    /// Enum declaration.
    ENUM_DECL = 0x1012,
    /// Record declaration.
    RECORD_DECL = 0x1013,
    /// Annotation type declaration (`@interface`).
    ANNOTATION_DECL = 0x1014,
    /// Method declaration.
    METHOD_DECL = 0x1015,
    /// Field declaration.
    FIELD_DECL = 0x1016,
    /// Constructor declaration.
    CONSTRUCTOR_DECL = 0x1017,
    /// Enum constant.
    ENUM_CONSTANT = 0x1018,
    /// Record component in record header.
    RECORD_COMPONENT = 0x1019,
    /// Static or instance initializer block.
    INITIALIZER_BLOCK = 0x101A,

    // --- 0x1020: Statements ---
    /// Block statement (`{ ... }`).
    BLOCK = 0x1020,
    /// Local variable declaration statement.
    LOCAL_VAR_DECL = 0x1021,
    /// `if` statement.
    IF_STMT = 0x1022,
    /// `for` statement (classic).
    FOR_STMT = 0x1023,
    /// Enhanced `for` (for-each) statement.
    FOR_EACH_STMT = 0x1024,
    /// `while` statement.
    WHILE_STMT = 0x1025,
    /// `do-while` statement.
    DO_WHILE_STMT = 0x1026,
    /// `switch` statement.
    SWITCH_STMT = 0x1027,
    /// `return` statement.
    RETURN_STMT = 0x1028,
    /// `throw` statement.
    THROW_STMT = 0x1029,
    /// `try` statement (including try-with-resources).
    TRY_STMT = 0x102A,
    /// `break` statement.
    BREAK_STMT = 0x102B,
    /// `continue` statement.
    CONTINUE_STMT = 0x102C,
    /// `assert` statement.
    ASSERT_STMT = 0x102D,
    /// `synchronized` statement.
    SYNCHRONIZED_STMT = 0x102E,
    /// Labeled statement.
    LABELED_STMT = 0x102F,
    /// Expression statement.
    EXPR_STMT = 0x1030,
    /// Empty statement (`;`).
    EMPTY_STMT = 0x1031,
    /// `yield` statement (in switch expressions).
    YIELD_STMT = 0x1032,

    // --- 0x1040: Expressions ---
    /// Binary expression (`a + b`, `a && b`, etc.).
    BINARY_EXPR = 0x1040,
    /// Unary prefix expression (`-x`, `!x`, `++x`).
    UNARY_EXPR = 0x1041,
    /// Postfix expression (`x++`, `x--`).
    POSTFIX_EXPR = 0x1042,
    /// Cast expression (`(Type) expr`).
    CAST_EXPR = 0x1043,
    /// Ternary conditional expression (`a ? b : c`).
    TERNARY_EXPR = 0x1044,
    /// Assignment expression (`a = b`, `a += b`).
    ASSIGN_EXPR = 0x1045,
    /// Method call expression (`foo(args)`).
    CALL_EXPR = 0x1046,
    /// Field access expression (`obj.field`).
    FIELD_ACCESS_EXPR = 0x1047,
    /// Array access expression (`arr[i]`).
    ARRAY_ACCESS_EXPR = 0x1048,
    /// Object creation expression (`new Foo(args)`).
    NEW_EXPR = 0x1049,
    /// Array creation expression (`new int[n]`).
    NEW_ARRAY_EXPR = 0x104A,
    /// Lambda expression (`(params) -> body`).
    LAMBDA_EXPR = 0x104B,
    /// Method reference (`Foo::bar`).
    METHOD_REF_EXPR = 0x104C,
    /// `instanceof` expression (including pattern matching).
    INSTANCEOF_EXPR = 0x104D,
    /// Switch expression.
    SWITCH_EXPR = 0x104E,
    /// Literal expression (number, string, boolean, null).
    LITERAL_EXPR = 0x104F,
    /// Name expression (simple or qualified identifier).
    NAME_EXPR = 0x1050,
    /// Parenthesized expression (`(expr)`).
    PAREN_EXPR = 0x1051,
    /// `this` expression.
    THIS_EXPR = 0x1052,
    /// `super` expression.
    SUPER_EXPR = 0x1053,
    /// Class literal expression (`Foo.class`).
    CLASS_LITERAL_EXPR = 0x1054,
    /// Array initializer expression (`{1, 2, 3}`).
    ARRAY_INIT_EXPR = 0x1055,

    // --- 0x1060: Types ---
    /// Primitive type (`int`, `boolean`, etc.).
    PRIMITIVE_TYPE = 0x1060,
    /// Class/interface type (possibly qualified, with type arguments).
    CLASS_TYPE = 0x1061,
    /// Array type (`int[]`, `String[][]`).
    ARRAY_TYPE = 0x1062,
    /// Wildcard type (`?`, `? extends T`, `? super T`).
    WILDCARD_TYPE = 0x1063,
    /// `var` type (local variable type inference).
    VAR_TYPE = 0x1064,
    /// Type argument list (`<String, Integer>`).
    TYPE_ARG_LIST = 0x1065,
    /// Single type argument.
    TYPE_ARG = 0x1066,
    /// Type parameter list (`<T, U extends Comparable>`).
    TYPE_PARAM_LIST = 0x1067,
    /// Single type parameter.
    TYPE_PARAM = 0x1068,
    /// Type bound (`extends Foo & Bar`).
    TYPE_BOUND = 0x1069,

    // --- 0x1070: Patterns ---
    /// Type pattern (`Type name`).
    TYPE_PATTERN = 0x1070,
    /// Record pattern (`Point(int x, int y)`).
    RECORD_PATTERN = 0x1071,
    // 0x1072 reserved (was GUARDED_PATTERN — removed; `when` guards are flat
    // siblings in the switch label, with no dedicated node, matching PSI).
    /// Unnamed pattern (`_`).
    UNNAMED_PATTERN = 0x1073,

    // --- 0x1080: Auxiliary ---
    /// Simple name (declaration site).
    NAME = 0x1080,
    /// Name reference (use site).
    NAME_REF = 0x1081,
    /// Modifier list (annotations + keywords).
    MODIFIER_LIST = 0x1082,
    /// Annotation (`@Foo` or `@Foo(args)`).
    ANNOTATION = 0x1083,
    /// Annotation element (`value = expr`).
    ANNOTATION_ELEM = 0x1084,
    /// Parameter list.
    PARAM_LIST = 0x1085,
    /// Single parameter.
    PARAM = 0x1086,
    /// Argument list.
    ARG_LIST = 0x1087,
    /// Class body (`{ members }`).
    CLASS_BODY = 0x1088,
    /// Enum body (`{ constants; members }`).
    ENUM_BODY = 0x1089,
    /// Switch body (`{ cases }`).
    SWITCH_BODY = 0x108A,
    /// Switch case label (`case expr:`).
    SWITCH_CASE = 0x108B,
    /// Switch rule (`case expr -> stmt`).
    SWITCH_RULE = 0x108C,
    /// Catch clause.
    CATCH_CLAUSE = 0x108D,
    /// Finally clause.
    FINALLY_CLAUSE = 0x108E,
    /// Resource list in try-with-resources.
    RESOURCE_LIST = 0x108F,
    /// Throws clause.
    THROWS_LIST = 0x1090,
    /// Implements clause.
    IMPLEMENTS_LIST = 0x1091,
    /// Extends clause.
    EXTENDS_LIST = 0x1092,
    /// Permits clause (sealed classes).
    PERMITS_LIST = 0x1093,
    /// Variable declarator (`name = init`).
    DECLARATOR = 0x1094,
    /// Array dimensions (`[][]`).
    DIMENSIONS = 0x1095,
    /// Module declaration (`module { ... }`).
    MODULE_DECL = 0x1096,
    /// Module directive (`requires`, `exports`, etc.).
    MODULE_DIRECTIVE = 0x1097,
    /// Superclass clause (`extends Foo`).
    SUPER_CLASS = 0x1098,
    /// Module body (`{ directive* }`).
    MODULE_BODY = 0x1099,
    // =========================================================================
    // 0x2000–0x2FFF: Kotlin composite nodes
    // =========================================================================

    // --- 0x2000: File / top-level ---
    /// Kotlin source file.
    KT_SOURCE_FILE = 0x2000,
    /// Package directive (`package com.example`).
    KT_PACKAGE_DIRECTIVE = 0x2002,
    /// Import directive (`import foo.bar`).
    KT_IMPORT_DIRECTIVE = 0x2003,
    // 0x2004 reserved (was KT_IMPORT_LIST — removed; imports are flat children of
    // the source file, with no list wrapper, matching PSI).

    // --- 0x2010: Declarations ---
    /// Class or interface declaration.
    KT_CLASS_DECL = 0x2010,
    /// Object declaration (a companion object is one with the `companion` modifier).
    KT_OBJECT_DECL = 0x2011,
    // 0x2012 reserved (was KT_COMPANION_OBJECT — removed; companion objects are
    // KT_OBJECT_DECL nodes carrying the `companion` modifier, matching PSI).
    /// Function declaration.
    KT_FUN_DECL = 0x2013,
    /// Property declaration (`val`/`var`).
    KT_PROPERTY_DECL = 0x2014,
    /// Type alias declaration.
    KT_TYPEALIAS_DECL = 0x2015,
    /// Secondary constructor.
    KT_SECONDARY_CONSTRUCTOR = 0x2016,
    /// `init` block.
    KT_INIT_BLOCK = 0x2017,
    /// Enum entry.
    KT_ENUM_ENTRY = 0x2018,
    /// Primary constructor.
    KT_PRIMARY_CONSTRUCTOR = 0x2019,
    /// Class parameter (in primary constructor).
    KT_CLASS_PARAM = 0x201A,

    // --- 0x2020: Statements ---
    /// Block (`{ ... }`).
    KT_BLOCK = 0x2020,
    /// `for` statement.
    KT_FOR_STMT = 0x2021,
    /// `while` statement.
    KT_WHILE_STMT = 0x2022,
    /// `do-while` statement.
    KT_DO_WHILE_STMT = 0x2023,
    /// Assignment statement.
    KT_ASSIGNMENT_STMT = 0x2024,

    // --- 0x2030: Expressions ---
    /// Binary expression (`a + b`).
    KT_BINARY_EXPR = 0x2030,
    /// Unary prefix expression (`-x`, `!x`).
    KT_UNARY_EXPR = 0x2031,
    /// Postfix expression (`x++`, `x!!`).
    KT_POSTFIX_EXPR = 0x2032,
    /// `as` / `as?` cast expression.
    KT_AS_EXPR = 0x2033,
    /// `is` / `!is` type check expression.
    KT_IS_EXPR = 0x2034,
    /// `in` / `!in` containment expression.
    KT_IN_EXPR = 0x2035,
    /// Elvis expression (`a ?: b`).
    KT_ELVIS_EXPR = 0x2036,
    /// Infix function call expression (`a foo b`).
    KT_INFIX_EXPR = 0x2037,
    /// Call expression (`foo(args)` or `foo { ... }`).
    KT_CALL_EXPR = 0x2038,
    /// Dot-qualified expression (`a.b`).
    KT_DOT_EXPR = 0x2039,
    /// Safe-access expression (`a?.b`).
    KT_SAFE_ACCESS_EXPR = 0x203A,
    /// Index access expression (`a[i]`).
    KT_INDEX_EXPR = 0x203B,
    /// Lambda expression (`{ params -> body }`).
    KT_LAMBDA_EXPR = 0x203C,
    /// `if` expression.
    KT_IF_EXPR = 0x203D,
    /// `when` expression.
    KT_WHEN_EXPR = 0x203E,
    /// `try` expression.
    KT_TRY_EXPR = 0x203F,
    /// Jump expression (`return`, `throw`, `break`, `continue`).
    KT_JUMP_EXPR = 0x2040,
    /// Object literal (`object : Foo { ... }`).
    KT_OBJECT_LITERAL = 0x2041,
    /// Callable reference (`Foo::bar`).
    KT_CALLABLE_REF = 0x2042,
    /// Parenthesized expression (`(expr)`).
    KT_PAREN_EXPR = 0x2043,
    /// Literal expression (number, string, boolean).
    KT_LITERAL_EXPR = 0x2044,
    /// Name expression (identifier reference).
    KT_NAME_EXPR = 0x2045,
    /// `this` expression.
    KT_THIS_EXPR = 0x2046,
    /// `super` expression.
    KT_SUPER_EXPR = 0x2047,
    /// String template expression.
    KT_STRING_TEMPLATE_EXPR = 0x2048,
    /// Labeled expression (`label@ expr`).
    KT_LABELED_EXPR = 0x2049,
    /// Annotated expression (`@Ann expr`).
    KT_ANNOTATED_EXPR = 0x204A,
    /// Spread expression (`*array`).
    KT_SPREAD_EXPR = 0x204B,
    /// Range expression (`a..b`, `a..<b`).
    KT_RANGE_EXPR = 0x204C,
    /// Collection literal expression (`[a, b, c]`).
    KT_COLLECTION_LITERAL_EXPR = 0x204D,
    /// Anonymous function expression (`fun(x: Int) { ... }`).
    KT_ANONYMOUS_FUN_EXPR = 0x204E,

    // --- 0x2050: Types ---
    /// Nullable type (`T?`).
    KT_NULLABLE_TYPE = 0x2050,
    /// Function type (`(A, B) -> C`).
    KT_FUNCTION_TYPE = 0x2051,
    /// User type (named type reference).
    KT_USER_TYPE = 0x2052,
    /// Parenthesized type.
    KT_PAREN_TYPE = 0x2053,
    /// Definitely non-null type (`T & Any`).
    KT_DEFINITELY_NON_NULL_TYPE = 0x2054,
    /// Type argument list (`<T, U>`).
    KT_TYPE_ARG_LIST = 0x2055,
    /// Type projection (`out T`, `in T`, `*`).
    KT_TYPE_PROJECTION = 0x2056,
    /// Type parameter list.
    KT_TYPE_PARAM_LIST = 0x2057,
    /// Type parameter.
    KT_TYPE_PARAM = 0x2058,
    /// Type constraint list (`where T : Foo`).
    KT_TYPE_CONSTRAINT_LIST = 0x2059,
    /// Type constraint.
    KT_TYPE_CONSTRAINT = 0x205A,
    /// Receiver type (in extension functions).
    KT_RECEIVER_TYPE = 0x205B,

    // --- 0x2060: When constructs ---
    /// When subject (`when (expr)`).
    KT_WHEN_SUBJECT = 0x2060,
    /// When entry (`condition -> body`).
    KT_WHEN_ENTRY = 0x2061,
    /// When condition.
    KT_WHEN_CONDITION = 0x2062,

    // --- 0x2070: Auxiliary ---
    /// Simple name (declaration site).
    KT_NAME = 0x2070,
    /// Name reference (use site).
    KT_NAME_REF = 0x2071,
    /// Modifier list.
    KT_MODIFIER_LIST = 0x2072,
    /// Annotation.
    KT_ANNOTATION = 0x2073,
    /// Annotation entry.
    KT_ANNOTATION_ENTRY = 0x2074,
    /// Parameter list.
    KT_PARAM_LIST = 0x2075,
    /// Parameter.
    KT_PARAM = 0x2076,
    /// Value argument list.
    KT_VALUE_ARG_LIST = 0x2077,
    /// Value argument.
    KT_VALUE_ARG = 0x2078,
    /// Class body (also used for enum bodies — KtDeclaration covers enum entries).
    KT_CLASS_BODY = 0x2079,
    // 0x207A reserved (was KT_ENUM_BODY — removed; enum bodies are KT_CLASS_BODY
    // nodes, with no dedicated wrapper, matching PSI).
    /// Property getter.
    KT_GETTER = 0x207B,
    /// Property setter.
    KT_SETTER = 0x207C,
    /// Explicit backing field (`field: Type = expr`).
    KT_BACKING_FIELD = 0x20B0,
    /// Property delegate (`by expr`).
    KT_PROPERTY_DELEGATE = 0x207D,
    /// Delegation specifier.
    KT_DELEGATION_SPECIFIER = 0x207F,
    /// Constructor delegation call (`this(...)` / `super(...)`).
    KT_CONSTRUCTOR_DELEGATION_CALL = 0x2080,
    /// Lambda parameter list.
    KT_LAMBDA_PARAM_LIST = 0x2081,
    /// Lambda parameter.
    KT_LAMBDA_PARAM = 0x2082,
    /// Catch clause.
    KT_CATCH_CLAUSE = 0x2083,
    /// Finally clause.
    KT_FINALLY_CLAUSE = 0x2084,
    /// Destructuring declaration (`val (a, b) = ...`).
    KT_DESTRUCTURING_DECL = 0x2085,
    /// Destructuring component (individual element in destructuring).
    KT_DESTRUCTURING_COMPONENT = 0x208C,
    /// Context receiver list (`context(Foo, Bar)`).
    KT_CONTEXT_RECEIVER_LIST = 0x2086,
    /// Label (`name@`).
    KT_LABEL = 0x2087,
    /// Class parameter list (in primary constructor).
    KT_CLASS_PARAM_LIST = 0x2088,
    /// Super type list.
    KT_SUPER_TYPE_LIST = 0x2089,
    // 0x208A reserved (was KT_FUNCTION_BODY — removed; function bodies are emitted
    // as a bare KT_BLOCK or `= expr` (or EXPRESSION_BODY_STUB in diet mode), with
    // no dedicated wrapper, matching PSI).
    /// When entry guard condition (`if expr` after conditions).
    KT_WHEN_GUARD = 0x208B,
    // =========================================================================
    // 0x3000–0x3FFF: Scala composite nodes (future)
    // 0x4000–0x4FFF: Groovy composite nodes (future)
    // 0x5000–0x5FFF: Clojure composite nodes (future)
    // =========================================================================
}
}

mod kind_impl;

#[cfg(test)]
mod tests;
