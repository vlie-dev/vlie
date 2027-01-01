//! enable: K20003
//! tests: K21001 jump-in-condition-or-operand
// What a jump inside an expression keeps from running, the rest of its operands
// and the branches of its condition, starts from the state the jump leaves.
fun use(value: Int) {}

fun both(first: Int, second: Int) {}

fun branches(): Int {
    val missing: Int
    val set: Int
    set = 1
    if (return 1) {
 //               ^ K20003
        use(missing)
     //     ^ K21001
    } else {
        set = 2
     // ^ K21002
    }
}

fun loopBody(): Int {
    val missing: Int
    while (return 1) {
 //                  ^ K20003
        use(missing)
     //     ^ K21001
    }
}

fun argument(): Int {
    val missing: Int
    both(return 1, missing)
 //                ^ K20003
 //                ^ K21001
}

fun operand(): Boolean {
    val missing: Boolean
    return (return false) && missing
 //                          ^ K20003
 //                          ^ K21001
}

fun laterCondition(): Int {
    val missing: Int
    when {
        return 1 -> use(missing)
     //             ^ K20003
     //                 ^ K21001
        else -> use(2)
    }
}
