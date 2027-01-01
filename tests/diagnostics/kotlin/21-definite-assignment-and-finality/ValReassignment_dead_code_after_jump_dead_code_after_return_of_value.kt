//! enable: K20003
//! varies: the `val` has its value from its declaration
//! tests: K21002 dead-code-after-jump
// The dead assignment after the `return` starts from the state the `return`
// left, where `once` already holds its value.
fun reassignInDeadCode(): Int {
    val once: Int = 1
    return once
    once = 2
 // ^ K20003
 // ^ K21002
}
