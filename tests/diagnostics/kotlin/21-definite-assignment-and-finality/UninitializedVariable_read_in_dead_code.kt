//! enable: K20003
//! varies: the dead read is a call argument of its own statement
//! tests: K21001 read-in-dead-code
// The dead call after the `return` starts from the state the `return` left,
// where `before` is still unassigned.
fun use(value: Int) {}

fun readInDeadCode(): Int {
    val before: Int
    return 1
    use(before)
 // ^ K20003
 //     ^ K21001
}
