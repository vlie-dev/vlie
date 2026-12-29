//! verdict: kotlinc 2.4.20 reject h=a7221aeb4acbcfdf UNINITIALIZED_VARIABLE@13:12 UNINITIALIZED_VARIABLE@24:12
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
