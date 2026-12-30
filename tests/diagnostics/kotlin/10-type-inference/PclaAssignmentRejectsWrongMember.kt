//! verdict: kotlinc 2.5.0 reject h=0b0c056130ccd920 UNRESOLVED_REFERENCE@11:19
interface AssignmentSink<T> {
    fun get(): T
}
fun <T> assignmentBuild(block: AssignmentSink<T>.() -> Unit): T = TODO()
fun fromAssignment(): Int {
    val result = assignmentBuild {
        var variable = get()
        variable = 1
    }
    return result.length //~ K06004
}
