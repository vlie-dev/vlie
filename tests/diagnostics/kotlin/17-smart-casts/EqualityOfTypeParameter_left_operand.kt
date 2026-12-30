//! language-version: 2.4
//! tests: K11003 untrusted-equals
//! verdict: kotlinc 2.5.0 reject h=0e69e250b8fa5fce ARGUMENT_TYPE_MISMATCH@8:75 ARGUMENT_TYPE_MISMATCH@9:76 ARGUMENT_TYPE_MISMATCH@11:15 ARGUMENT_TYPE_MISMATCH@14:61 ARGUMENT_TYPE_MISMATCH@15:77
// The `equals` of a type parameter's bound is one that a class can replace.
fun take(value: Any) = value
fun takeString(value: String) = value

fun <T : CharSequence?> variable(t: T, s: String): Any = if (t == s) take(t) else "" //~ K11003 untrusted-equals
fun <T : CharSequence?> template(t: T, n: Int): Any = if (t == "x$n") take(t) else "" //~ K11003 untrusted-equals
fun <T : CharSequence?> subject(t: T, s: String): Any = when (t) {
    s -> take(t) //~ K11003 untrusted-equals
    else -> ""
}
fun <T : Int?> number(t: T, n: Int): Any = if (t == n) take(t) else "" //~ K11003 untrusted-equals
fun <T : CharSequence?> cast(t: T, s: String): Any = if (t == s) takeString(t) else "" //~ K11003 untrusted-equals
