//! tests: K21001 nothing-branch
//! verdict: kotlinc 2.4.20 accept h=a389ad5b33a7373c
//! expect: none
fun assigned(c: Boolean): Int {
    val x: Int
    if (c) x = 1 else error("no value")
    return x
}

fun assignedInLambda(c: Boolean): Int {
    val x: Int
    run { if (c) x = 1 else error("no value") }
    return x
}
