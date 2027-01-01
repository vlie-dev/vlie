//! enable: K20003
//! tests: K21001 jump-inside-expression
// The rest of an expression that can complete without its jump is live, so
// the jump's state doesn't reach the dead code after the whole statement,
// which only the later jumps precede. Each of them leaves `x` assigned.
fun use(value: Int) {}

fun elvisInSubject(a: Int?): Int {
    val x: Int
    when (a ?: return 0) {
        1 -> { x = 1; return 1 }
        else -> { x = 2; return 2 }
    }
    use(x)
 // ^ K20003
}

fun shortCircuitInCondition(c: Boolean): Int {
    val x: Int
    if (c || return 0) {
        x = 1
        return 1
    } else {
 //        ^ K20003
        x = 2
        return 2
    }
    use(x)
}

fun branchOfAReturnedIf(a: Int?): Int {
    val x: Int
    return if (a == null) { return 0 } else { x = a; x }
    use(x)
 // ^ K20003
}

fun oneArmLeavesItUnassigned(a: Int?): Int {
    val x: Int
    when (a ?: return 0) {
        1 -> { x = 1; return 1 }
        else -> return 2
    }
    use(x)
 // ^ K20003
 //     ^ K21001
}
