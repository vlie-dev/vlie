//! verdict: kotlinc 2.4.20 reject h=21a05b5bc9235805 UNSAFE_CALL@8:17 UNSAFE_CALL@16:17 UNSAFE_CALL@29:17 UNSAFE_CALL@37:17 UNSAFE_CALL@47:17 UNSAFE_CALL@55:17 UNSAFE_CALL@68:17
fun afterConstantBranchBreak(value: String?, stop: Boolean): Int {
    do {
        if (false) break
        value!!
        if (stop) break
    } while (true)
    return value.length //~ K12004 break-before-assertion
}

fun afterContinue(value: String?, skip: Boolean, repeat: Boolean): Int {
    do {
        if (skip) continue
        value!!
    } while (repeat)
    return value.length //~ K12004 continue-before-assertion
}

fun afterFinallyWrite(input: String?, next: String?, stop: Boolean): Int {
    var value = input
    do {
        try {
            value!!
            if (stop) break
        } finally {
            value = next
        }
    } while (true)
    return value.length //~ K12004 finally-write
}

fun afterLabeledContinue(value: String?, enter: Boolean, repeat: Boolean): Int {
    outer@ do {
        while (enter) { continue@outer }
        value!!
    } while (repeat)
    return value.length //~ K12004 continue-before-assertion
}

fun afterBackEdgeWrite(input: String?, next: String?, stop: Boolean): Int {
    var value = input
    value!!
    do {
        if (stop) break
        value = next
    } while (true)
    return value.length //~ K12004 loop-write
}

fun afterEmptyFor(value: String?, flags: List<Boolean>): Int {
    for (flag in flags) {
        value!!
        if (flag) break
    }
    return value.length //~ K12004 empty-loop
}

fun continueBeforeFinallyWrite(input: String?, next: String?, skip: Boolean, repeat: Boolean): Int {
    var value = input
    do {
        try {
            value!!
            if (skip) continue
        } finally {
            value = next
        }
    } while (repeat)
    return value.length //~ K12004 finally-write
}
