//! tests: K10003 unread-constraint
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=0c84f088c1f44493
// A callable reference constrains the type parameters its function type names,
// even where inference reads no bound from it.
class Form {
    fun child(): String = ""
}
fun named(x: Int): String = ""
fun <A, B> apply2(f: (A) -> B): B = TODO()
fun <T, R> read(owner: T, f: (T) -> R): R = f(owner)
fun use() {
    val a = apply2(::named)
    val b = read(Form(), Form::child)
}
