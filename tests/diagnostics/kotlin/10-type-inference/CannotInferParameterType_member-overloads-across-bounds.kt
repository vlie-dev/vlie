//! tests: K10006 member-overloads-across-bounds
//! verdict: kotlinc 2.5.0 accept h=b5b83b63d770b00d RETURN_VALUE_NOT_USED_COERCION@30:31 RETURN_VALUE_NOT_USED_COERCION@31:28 RETURN_VALUE_NOT_USED_COERCION@35:31 RETURN_VALUE_NOT_USED_COERCION@36:28 RETURN_VALUE_NOT_USED_COERCION@40:28
//! expect: none
// Methods of unrelated bounds whose parameters differ only in type
// arguments stay overloads, in either bound order, so the plain argument
// picks the one that types the lambda. A method the bounds declare alike
// is one candidate, and the most specific of all bounds' methods is
// selected.
interface Ints {
    fun visit(x: List<Int>, f: java.util.function.Consumer<Int>)
}
interface Strings {
    fun visit(x: List<String>, f: java.util.function.Consumer<String>)
}
interface Left {
    fun <P> feed(make: () -> P, use: (P) -> Unit)
}
interface Right {
    fun <Q> feed(make: () -> Q, use: (Q) -> Unit)
}

interface AnyText {
    fun f(x: Any): Int
}
interface StringText {
    fun f(x: String): String
}

fun <T> intsFirst(t: T, ints: List<Int>, strings: List<String>) where T : Ints, T : Strings {
    t.visit(strings) { s -> s.length }
    t.visit(ints) { i -> i.inc() }
}

fun <T> stringsFirst(t: T, ints: List<Int>, strings: List<String>) where T : Strings, T : Ints {
    t.visit(strings) { s -> s.length }
    t.visit(ints) { i -> i.inc() }
}

fun <T> alike(t: T) where T : Left, T : Right {
    t.feed({ 1 }, { p -> p.inc() })
}

fun <T> anyFirst(t: T) where T : AnyText, T : StringText {
    val s: String = t.f("")
    val i: Int = t.f(1)
}

fun <T> stringFirst(t: T) where T : StringText, T : AnyText {
    val s: String = t.f("")
    val i: Int = t.f(1)
}

fun smartCast(x: Any) {
    if (x is AnyText && x is StringText) {
        val s: String = x.f("")
    }
}
