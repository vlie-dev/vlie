//! verdict: kotlinc 2.4.20 reject h=8e69c94074b07e83 NOT_A_FUNCTION_LABEL@5:17 NOT_A_FUNCTION_LABEL@10:15
inline fun run(block: () -> Unit) = block()

fun labeledCall() {
    here@ run { return@here } //~ K19006 label-on-a-call
}

fun labeledLoop() {
    here@ while (true) {
        run { return@here } //~ K19006 label-on-a-loop
    }
}

fun labeledLambda() {
    run here@{ return@here }
}
