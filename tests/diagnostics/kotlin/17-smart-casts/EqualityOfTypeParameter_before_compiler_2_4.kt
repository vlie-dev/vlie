//! language-version: 2.3
//! kotlin-compiler: 2.3.21
//! expect: none
//! verdict: kotlinc 2.3.21 accept h=a771ec7ce142e448
// This compiler trusts the `equals` of every type parameter's type.
fun take(value: Any) = value
fun takeString(value: String) = value

fun <T : CharSequence?> variable(t: T, s: String): Any = if (t == s) take(t) else ""
fun <T : CharSequence?> template(t: T, n: Int): Any = if (t == "x$n") take(t) else ""
fun <T : CharSequence?> subject(t: T, s: String): Any = when (t) {
    s -> take(t)
    else -> ""
}
fun <T : Int?> number(t: T, n: Int): Any = if (t == n) take(t) else ""
fun <T : CharSequence?> cast(t: T, s: String): Any = if (t == s) takeString(t) else ""
