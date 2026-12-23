//! verdict: kotlinc 2.4.20 reject h=52d90a2eba6d91c0 UNRESOLVED_LABEL@19:22 UNRESOLVED_LABEL@35:25 UNRESOLVED_LABEL@41:17
inline fun run(block: () -> Unit) = block()
inline fun <T> compute(block: () -> T): T = block()
infix fun Int.apply(block: () -> Unit) = block()

fun function() {
    run { return@function }
}

fun callee() {
    run { return@run }
    run() { return@run }
    run(block = { return@run })
    1 apply { return@apply }
}

fun labeled() {
    run here@{ return@here }
    run here@{ return@run } //~ K06002 explicit-label-hides-the-callee
}

fun anonymousFunction() {
    val f = here@ fun(): Int { return@here 1 }
    run(fun() { return@run })
    f()
}

class Members {
    fun method() {
        run { return@method }
    }

    val property: Int
        get() {
            run { return@property } //~ K06002 accessor-has-no-label
            return 1
        }
}

fun unknown() {
    run { return@nowhere } //~ K06002 unknown-label
}
