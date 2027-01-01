//! enable: K20003
//! tests: K21001 assigned-read-in-dead-code
// Near miss: `before` is assigned before the `return`, so reading it in the
// dead code after the `return` is no uninitialized read.
fun use(value: Int) {}

fun readAssignedInDeadCode(): Int {
    val before: Int
    before = 1
    return before
    use(before)
 // ^ K20003
}
