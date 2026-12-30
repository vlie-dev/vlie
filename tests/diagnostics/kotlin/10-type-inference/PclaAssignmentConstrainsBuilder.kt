//! verdict: kotlinc 2.5.0 accept h=88c4216ab82a702e RETURN_VALUE_NOT_USED_COERCION@13:18
//! expect: none
interface AssignmentSink<T> {
    fun get(): T
}

fun <T> assignmentBuild(block: AssignmentSink<T>.() -> Unit): T = TODO()

fun fromAssignment(): Int {
    val result = assignmentBuild {
        var variable = get()
        variable = "text"
        variable.length
    }
    return result.length
}
