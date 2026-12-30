//! verdict: kotlinc 2.4.20 reject h=09f63dc97952b6e0 UNSAFE_CALL@7:17 UNSAFE_CALL@15:17 UNSAFE_CALL@23:17 UNSAFE_CALL@31:17 UNSAFE_CALL@40:17 UNSAFE_CALL@50:17 UNSAFE_CALL@62:17
fun inlineBreakBeforeAssertion(value: String?, stop: Boolean): Int {
    do {
        run { if (stop) break }
        value!!
    } while (false)
    return value.length //~ K12004 break-before-assertion
}

fun forEachBreak(value: String?, flags: List<Boolean>): Int {
    do {
        flags.forEach { if (it) break }
        value!!
    } while (false)
    return value.length //~ K12004 break-before-assertion
}

fun forEachContinue(value: String?, flags: List<Boolean>, repeat: Boolean): Int {
    do {
        flags.forEach { if (it) continue }
        value!!
    } while (repeat)
    return value.length //~ K12004 continue-before-assertion
}

fun labeledBreak(value: String?, flags: List<Boolean>): Int {
    outer@ do {
        flags.forEach { flag -> run { if (flag) break@outer } }
        value!!
    } while (false)
    return value.length //~ K12004 break-before-assertion
}

fun whileBreak(input: String?, stop: Boolean): Int {
    var value = input
    while (value == null) {
        run { if (stop) break }
        value = ""
    }
    return value.length //~ K12004 break-before-assertion
}

inline fun sourceRun(block: () -> Unit) { block() }

fun sourceBreakBeforeAssertion(value: String?, stop: Boolean): Int {
    do {
        sourceRun(block = { if (stop) break })
        value!!
    } while (false)
    return value.length //~ K12004 break-before-assertion
}

fun repeatedCallback(input: String?, flags: List<Boolean>): Int {
    var value = input
    while (true) {
        value!!
        flags.forEach { flag ->
            if (flag) break
            value = null
        }
    }
    return value.length //~ K12004 loop-write
}
