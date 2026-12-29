//! verdict: kotlinc 2.4.20 reject h=575a44a5d5ddd76e UNRESOLVED_LABEL@6:17
//! tests: K06002 unresolved-return-label
fun <R> run(block: () -> R): R = block()

fun f() {
    run { return@missing }
             // ^^^^^^^^ K06002
}
