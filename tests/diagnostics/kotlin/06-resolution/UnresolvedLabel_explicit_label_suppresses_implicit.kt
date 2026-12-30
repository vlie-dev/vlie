//! verdict: kotlinc 2.4.20 reject h=45a19ddf8f94e619 UNRESOLVED_LABEL@6:23
//! tests: K06002 explicit-label-suppresses-implicit
fun <R> run(block: () -> R): R = block()

fun f() {
    run(outer@{ return@run })
                   // ^^^^ K06002
}
