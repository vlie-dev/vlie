//! tests: K17001 nullable-use
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=a074fd32c40a466d
// An unstable nullable property read under a null check reports nothing when
// the surrounding context already accepts a nullable value.
class Box(var name: String?)
class TextInner(val text: String?)
class Cell(var inner: TextInner)

fun acceptNull(s: String?) {}

fun nullableUses(b: Box, c: Cell): String? {
    if (b.name != null) {
        val typed: String? = b.name
        val inferred = b.name
        var dst: String? = null
        dst = b.name
        val eq = b.name == "x"
        val chk = b.name is String
        val tpl = "${b.name}"
        acceptNull(b.name)
        println(typed)
        println(inferred)
        println(dst)
        println(eq)
        println(chk)
        println(tpl)
        return b.name
    }
    if (c.inner.text != null) {
        val t: String? = c.inner.text
        acceptNull(c.inner.text)
        return t
    }
    return null
}

fun exprBodyNullable(b: Box): String? = if (b.name != null) b.name else null
