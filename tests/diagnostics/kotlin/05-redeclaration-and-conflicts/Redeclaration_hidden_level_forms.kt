//! verdict: kotlinc 2.5.0 reject h=706c1917e789e7e9 REDECLARATION@23:5 REDECLARATION@25:5 REDECLARATION@29:5 REDECLARATION@31:5
//! tests: K05001 hidden-level-forms
import kotlin.DeprecationLevel.ERROR as HIDDEN
import kotlin.DeprecationLevel.HIDDEN as Gone

@Deprecated("", level = (DeprecationLevel.HIDDEN))
val parenthesized = 1
val parenthesized = 2

@Deprecated("", ReplaceWith(""), DeprecationLevel.HIDDEN)
val positional = 1
val positional = 2

@Deprecated("", level = Gone)
val renamed = 1
val renamed = 2

@all:Deprecated("", level = Gone)
val everywhere = 1
val everywhere = 2

@Deprecated("", level = HIDDEN)
val named = 1
 // ^^^^^ K05001
val named = 2
 // ^^^^^ K05001

@Deprecated("", level = ((DeprecationLevel.ERROR)))
val deprecated = 1
 // ^^^^^^^^^^ K05001
val deprecated = 2
 // ^^^^^^^^^^ K05001
