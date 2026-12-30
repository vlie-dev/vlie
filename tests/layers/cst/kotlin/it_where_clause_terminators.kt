//! cst: full
val <T> T.p: String where T : CharSequence, T : Appendable get() = ""
var <T> T.q: String where T : CharSequence get() = "" set(value) {}
val <T> T.p: String where T : CharSequence
    get() = ""
fun <T> f(x: T): T where T : Any = x
fun <T> g(x: T): T where T : Any { return x }
