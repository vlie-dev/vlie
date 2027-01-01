//! enable: K20003
//! tests: K21001 dead-loop
// A loop in dead code is checked like a live one: what a pass over its body
// assigns, a later pass and the code after the loop may see.
fun use(value: Int) {}

fun assignedInTheBody(c: Boolean): Int {
    val x: Int
    return 1
    while (c) {
 // ^ K20003
        x = 1
     // ^ K21002
    }
    use(x)
 //     ^ K21001
}

fun branchesInDeadCode(c: Boolean): Int {
    val x: Int
    return 1
    if (c) {
 // ^ K20003
        return 2
    } else {
        x = 1
    }
    use(x)
 //     ^ K21001
}
