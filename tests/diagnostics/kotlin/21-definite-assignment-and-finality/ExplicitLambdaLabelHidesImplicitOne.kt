//! enable: K20003
//! verdict: kotlinc 2.5.0 reject h=9f19dd1ebd4fe8d8 UNINITIALIZED_VARIABLE@21:12 UNINITIALIZED_VARIABLE@31:12
// `return@name` leaves the innermost function literal of that name, whether
// the name is written on the literal or is the called function's. A literal
// with a written label doesn't have the function's name.
fun explicitAroundImplicit(): Int {
    val value: Int
    run run@{
        run { return@run }
        value = 1
    }
    return value
}

fun implicitAroundExplicit(): Int {
    val value: Int
    run {
        run inner@{ return@run }
        value = 1 //~ K20003
    }
    return value
        // ^^^^^ K21001
}

fun explicitAroundExplicit(): Int {
    val value: Int
    run run@{
        run inner@{ return@run }
        value = 1 //~ K20003
    }
    return value
        // ^^^^^ K21001
}

fun explicitInsideExplicit(): Int {
    val value: Int
    run name@{
        run name@{ return@name }
        value = 1
    }
    return value
}
