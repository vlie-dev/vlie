//! verdict: kotlinc 2.4.20 accept h=2ec85a2a5313677e
//! expect: none
//! tests: K12004 inline-loop-exit-after-assertion
fun inlineBreak(value: String?, stop: Boolean): Int {
    while (true) {
        value!!
        run { if (stop) break }
    }
    return value.length
}

fun inlineContinue(value: String?, flags: List<Boolean>, repeat: Boolean): Int {
    do {
        value!!
        flags.forEach { if (it) continue }
    } while (repeat)
    return value.length
}

fun nestedInlineBreak(value: String?, flags: List<Boolean>): Int {
    outer@ do {
        value!!
        flags.forEach { flag -> run { if (flag) break@outer } }
    } while (false)
    return value.length
}

inline fun invokeInline(block: () -> Unit) { block() }

fun sourceInlineBreak(value: String?, stop: Boolean): Int {
    do {
        value!!
        invokeInline { if (stop) break }
    } while (false)
    return value.length
}

fun assignedBeforeNonlocalBreak(stop: Boolean): Int {
    val value: Int
    while (true) {
        run { if (stop) { value = 1; break } }
    }
    return value
}
