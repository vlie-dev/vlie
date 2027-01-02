//! verdict: kotlinc 2.5.0 reject h=c59542f8028d5ea6 CONFLICTING_OVERLOADS@15:1 CONFLICTING_OVERLOADS@17:1 CONFLICTING_OVERLOADS@21:1 CONFLICTING_OVERLOADS@23:1
//! tests: K05003 hidden-level-forms
import kotlin.DeprecationLevel.ERROR as HIDDEN
import kotlin.DeprecationLevel.HIDDEN as Gone

@Deprecated("", level = (DeprecationLevel.HIDDEN))
fun parenthesized() {}
fun parenthesized() {}

@Deprecated("", level = Gone)
fun renamed() {}
fun renamed() {}

@Deprecated("", level = HIDDEN)
fun named() {}
 // ^^^^^ K05003
fun named() {}
 // ^^^^^ K05003

@Deprecated("", level = ((DeprecationLevel.ERROR)))
fun deprecated() {}
 // ^^^^^^^^^^ K05003
fun deprecated() {}
 // ^^^^^^^^^^ K05003
