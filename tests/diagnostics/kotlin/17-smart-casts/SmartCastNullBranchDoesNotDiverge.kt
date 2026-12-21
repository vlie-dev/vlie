fun nullableBranch(x: String?) {
    val y = if (x == null) null else 1
    x.length //~ K12004 nullable-tail
}

fun conditionalLoop(x: String?, c: Boolean) {
    if (x == null) while (c) {}
    x.length //~ K12004 conditional-loop
}

fun endlessLoop(x: String?) {
    if (x == null) while (true) {}
    x.length
}

fun innerBreak(x: String?) {
    if (x == null) while (true) {
        while (true) { break }
    }
    x.length
}

fun explicitBreak(x: String?, c: Boolean) {
    if (x == null) while (true) { if (c) break }
    x.length //~ K12004 explicit-break
}

fun outerBreak(x: String?) {
    if (x == null) outer@ while (true) {
        while (true) { break@outer }
    }
    x.length //~ K12004 outer-break
}

fun innerLabel(x: String?) {
    if (x == null) while (true) {
        inner@ while (true) { break@inner }
    }
    x.length
}

fun caughtThrow(x: String?) {
    if (x == null) try { throw Exception() } catch (e: Exception) {}
    x.length //~ K12004 catch-continues
}

fun nestedNull(x: String?, c: Boolean) {
    if (x == null) { if (c) null else return }
    x.length //~ K12004 nested-null
}

fun breakInWhenCondition(x: String?, c: Boolean) {
    if (x == null) while (true) {
        when {
            if (c) break else false -> {}
        }
    }
    x.length //~ K12004 break-in-when-condition
}
