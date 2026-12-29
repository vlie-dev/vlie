//! verdict: kotlinc 2.4.20 accept h=f58680b5cf366315
//! tests: K06004 explicit-type-arg-bare-call-with-trailing-lambda-resolves
//! expect: none
fun <T> runIt(block: () -> T): T = block()

fun f() {
    runIt<Unit> {
    }
}
