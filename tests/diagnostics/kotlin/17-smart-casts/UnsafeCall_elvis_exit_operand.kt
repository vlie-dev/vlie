//! expect: none
//! verdict: kotlinc 2.4.20 accept h=0ad8174575083f89
//! tests: K12004 elvis-exit-operand
// An elvis whose fallback never completes, `x ?: return`, `x ?: throw e`,
// `x ?: continue` or a call that returns `Nothing`, leaves only the path where
// `x` isn't null, so the code after it reads `x` as non-null, and writes on
// the diverging fallback do not invalidate unrelated continuation facts.
open class Base
class Sub : Base() {
    fun only(): Int = 1
}

fun takeString(s: String): Int = s.length

class Box(val name: String?)

fun ret(x: String?): Int {
    x ?: return 0
    return x.length
}

fun thrown(x: String?): Int {
    val y = x ?: throw IllegalStateException()
    return x.length + y.length
}

fun nothing(x: String?): Int {
    x ?: error("missing")
    return x.length
}

fun member(b: Box): Int {
    b.name ?: return 0
    return takeString(b.name)
}

fun loop(xs: List<String?>): Int {
    var total = 0
    for (x in xs) {
        x ?: continue
        total += x.length
    }
    return total
}

fun safeCast(x: Base): Int {
    x as? Sub ?: return 0
    return x.only()
}

fun fallbackWritePreservesUnrelated(a: String?, y: String?): Int {
    var x = a
    if (x == null) return 0
    y ?: return run {
        x = null
        0
    }
    return x.length
}
