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
