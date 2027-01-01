//! enable: K20003
//! tests: K21001 dead-code-after-jump
// Dead code after `throw`, `break` and `continue` starts from the state each
// jump left: a local assigned before the jump reads as assigned, one left
// unassigned does not, and a `val` assigned before it cannot be reassigned.
fun use(value: Int) {}

fun afterThrow(failure: Throwable): Int {
    val missing: Int
    val set: Int = 1
    throw failure
    use(set)
 // ^ K20003
    use(missing)
 //     ^ K21001
}

fun afterBreak(flag: Boolean) {
    while (flag) {
        val missing: Int
        val set: Int
        set = 1
        break
        use(set)
     // ^ K20003
        set = 2
     // ^ K21002
        use(missing)
     //     ^ K21001
    }
}

fun afterContinue(flag: Boolean) {
    while (flag) {
        val missing: Int
        continue
        use(missing)
     // ^ K20003
     //     ^ K21001
    }
}
