//! verdict: kotlinc 2.4.20 reject h=3bd72580441602e3 ASSIGNMENT_IN_EXPRESSION_CONTEXT@3:9 VAL_REASSIGNMENT@3:9
fun f(x: Int) {
    if (x = 1) {}
     // ^^^^^ K01065
    //  ^ K21002 parameter-assigned-in-condition
}
