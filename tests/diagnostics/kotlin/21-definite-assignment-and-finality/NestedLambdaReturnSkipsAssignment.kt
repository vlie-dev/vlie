// A return out of an enclosing `callsInPlace` lambda completes that lambda,
// so the code after its call can run before the local is assigned.
fun explicitLabel(skip: Boolean): Int {
    val value: Int
    run outer@{
        run {
            if (skip) return@outer
            value = 1
        }
    }
    println("done")
    return value
//         ^^^^^ K21001
}

fun functionName(skip: Boolean): Int {
    val value: Int
    with(skip) {
        if (this) return@with
        value = 1
    }
    println("done")
    return value
//         ^^^^^ K21001
}
