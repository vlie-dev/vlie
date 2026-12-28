//! verdict: kotlinc 2.4.20 reject h=9d0061f43a18c1bc ASSIGNMENT_IN_EXPRESSION_CONTEXT@3:12 VAL_REASSIGNMENT@3:12
fun f(x: Int) {
    while (x = 1) {}
        // ^^^^^ K01065
    //     ^ K21002 parameter-assigned-in-condition
}
