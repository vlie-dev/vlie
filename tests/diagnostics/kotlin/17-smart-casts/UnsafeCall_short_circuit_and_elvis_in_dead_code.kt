//! enable: K20003
//! verdict: kotlinc 2.5.0 reject h=665df62ea4469040 UNSAFE_CALL@26:17 UNSAFE_CALL@34:17 UNSAFE_CALL@42:13 UNSAFE_CALL@48:13 UNSAFE_CALL@54:13 UNSAFE_CALL@67:13 UNSAFE_CALL@75:13
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

fun conjunctionAfterNothing(x: String?, y: String?): Int {
    TODO("later")
    if (x != null && y != null) return x.length + y.length //~ K20003 after-nothing-call
    return 0
}

fun conjunctionAfterLoop(x: String?, open: Boolean): Int {
    while (true) { }
    if (x != null && open) return x.length //~ K20003 after-infinite-loop
    return 0
}

fun disjunctionAfterNothing(x: String?, y: String?): Int {
    TODO("later")
    if (x == null || y == null) return 0 else return x.length + y.length //~ K20003 after-nothing-call
}

fun insufficientGuard(x: String?, y: String?, open: Boolean): Int {
    TODO("later")
    if (x != null && open) { //~ K20003 after-nothing-call
        return y.length //~ K12004 dead-condition-near-miss
    }
    return 0
}

fun insufficientDisjunction(x: String?, y: String?): Int {
    TODO("later")
    if (x != null || y != null) { //~ K20003 after-nothing-call
        return x.length //~ K12004 dead-condition-near-miss
    }
    return 0
}

fun elvisInDeadCode(x: String?): Int {
    TODO("later")
    val y = x ?: "" //~ K20003 after-nothing-call
    return x.length + y.length //~ K12004 dead-elvis
}

fun elvisReturnInDeadCode(x: String?): Int {
    TODO("later")
    val y = x ?: return 0 //~ K20003 after-nothing-call
    return x.length + y.length //~ K12004 dead-elvis
}

fun standaloneElvisReturnInDeadCode(x: String?): Int {
    TODO("later")
    x ?: return 0 //~ K20003 after-nothing-call
    return x.length //~ K12004 dead-elvis
}

fun elvisReturnLive(x: String?): Int {
    val y = x ?: return 0
    return x.length + y.length
}

fun optionalWriteInDeadCode(p: String?, open: Boolean): Int {
    var x: String? = p
    if (x == null) return 0
    TODO("later")
    open && if (open) { x = null; true } else false //~ K20003 after-nothing-call
    return x.length //~ K12004 dead-right-operand-write
}

fun inPlaceWriteInDeadCode(p: String?, open: Boolean): Int {
    var x: String? = p
    if (x == null) return 0
    TODO("later")
    open && run { x = null; true } //~ K20003 after-nothing-call
    return x.length //~ K12004 dead-right-operand-write
}
