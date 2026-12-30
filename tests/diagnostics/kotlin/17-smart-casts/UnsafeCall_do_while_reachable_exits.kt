//! verdict: kotlinc 2.4.20 accept h=29fa5e8cc7764c2c
//! expect: none
//! tests: K12004 do-while-reachable-exits
fun afterNestedBreak(value: String?, repeat: Boolean): Int {
    outer@ do {
        while (repeat) {
            value!!
            break@outer
        }
        value!!
    } while (false)
    return value.length
}

fun afterFinallyAssert(value: String?, stop: Boolean): Int {
    do {
        try {
            if (stop) break
        } finally {
            value!!
        }
    } while (true)
    return value.length
}

fun afterOverriddenBreak(value: String?, stop: Boolean, done: Boolean): Int {
    do {
        if (stop) {
            try {
                break
            } finally {
                return 0
            }
        }
        value!!
        if (done) break
    } while (true)
    return value.length
}

fun conditionSmartCast(value: String?, repeat: Boolean): Int {
    var current = value
    do {
        current = value
        current!!
    } while (repeat)
    return current.length
}

fun afterOtherLoop(value: String?, repeat: Boolean): Int {
    do {
        while (repeat) { break }
        value!!
    } while (false)
    return value.length
}

fun afterWhileGuard(value: String?): Int {
    var current = value
    while (current == null) { current = "" }
    return current.length
}

fun afterWhileBreak(value: String?, repeat: Boolean): Int {
    while (true) {
        value!!
        if (repeat) break
    }
    return value.length
}

fun afterAssertedLabeledContinue(value: String?, enter: Boolean, repeat: Boolean): Int {
    outer@ do {
        value!!
        while (enter) { continue@outer }
    } while (repeat)
    return value.length
}

fun afterForLoop(value: String?, flags: List<Boolean>): Int {
    value!!
    for (flag in flags) { if (flag) break }
    return value.length
}

fun continueThroughFinally(value: String?, skip: Boolean, repeat: Boolean): Int {
    do {
        try {
            if (skip) continue
        } finally {
            value!!
        }
    } while (repeat)
    return value.length
}
