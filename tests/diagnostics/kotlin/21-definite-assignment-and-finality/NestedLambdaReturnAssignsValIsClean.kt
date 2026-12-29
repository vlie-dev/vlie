//! verdict: kotlinc 2.4.20 accept h=a1a5c1cb828bf496
//! expect: none
// Every return out of the enclosing lambda comes after the assignment, or
// passes the `finally` that makes it.
fun assignedBeforeReturn(skip: Boolean): Int {
    val value: Int
    run outer@{
        run {
            value = 1
            if (skip) return@outer
        }
        println("done")
    }
    return value
}

fun functionByName(next: Int): Int {
    val value: Int
    with(next) {
        if (this < 0) return@functionByName 0
        value = this
    }
    return value
}

fun assignedInFinally(skip: Boolean): Int {
    val value: Int
    run outer@{
        try {
            run {
                if (skip) return@outer
            }
        } finally {
            value = 1
        }
    }
    return value
}
