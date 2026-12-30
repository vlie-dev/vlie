//! language-version: 2.4
//! tests: K11003 template
//! tests: K11003 template-entry
//! tests: K11003 interpolated-literal
//! verdict: kotlinc 2.5.0 reject h=c0f33c5a78726d63 ARGUMENT_TYPE_MISMATCH@8:80 ARGUMENT_TYPE_MISMATCH@9:89 ARGUMENT_TYPE_MISMATCH@10:84
fun takesAny(a: Any) = a

fun <T : CharSequence?> template(t: T, n: Int): Any = if (t == "x$n") takesAny(t) else "" //~ K11003 template
fun <T : CharSequence?> templateEntry(t: T, n: Int): Any = when (t) { "x$n" -> takesAny(t); else -> "" } //~ K11003 template-entry
fun <T : CharSequence?> interpolatedLiteral(t: T): Any = if (t == "${1}") takesAny(t) else "" //~ K11003 interpolated-literal
