fun noop() {}

fun divergingCatch(x: String?): Int {
    try {
        if (x == null) return 0
    } catch (e: Exception) {
        return -1
    }
    return x.length
}

fun tryFinallyNoCatch(x: String?): Int {
    try {
        if (x == null) return 0
    } finally {
        noop()
    }
    return x.length
}

fun tryFinallyReadsInsideAndAfter(x: String?): Int {
    try {
        if (x == null) return 0
    } finally {
        x.length //~ K12004 finally-sees-early-exit
    }
    return x.length
}

fun catchWriteDoesNotPolluteNormalExit(initial: String?) {
    var x = initial
    if (x == null) return
    try {
        noop()
    } catch (e: Exception) {
        x = null
        return
    } finally {
        x.length //~ K12004 finally-sees-catch-write
    }
    x.length
}

fun finallyWriteClearsContinuation(initial: String?) {
    var x = initial
    if (x == null) return
    try {
        noop()
    } finally {
        x = null
    }
    x.length //~ K12004 finally-write
}

fun finallyAssertionReachesContinuation(x: String?): Int {
    try {
        noop()
    } finally {
        x!!
    }
    return x.length
}

fun divergingBodyCatchNarrows(x: String?): Int {
    try {
        throw Exception()
    } catch (e: Exception) {
        x!!
    }
    return x.length
}
