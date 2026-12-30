//! verdict: kotlinc 2.4.20 accept h=3620528f118effd9
//! tests: K10006 ordinary-lambda-receiver-binding
//! expect: none
// A bare call inside an ordinary, non-builder lambda without an expected
// receiver must resolve through normal lexical scope. Lambda receiver
// lookup falls through when no receiver was bound for the lambda.
// A written type argument supplies the otherwise unconstrained type
// parameter of withPlain, isolating the receiver-binding near miss.
fun helper(): Int = 1

fun <T> withPlain(action: () -> Unit) {
    action()
}

fun use() {
    withPlain<Int> {
        // No receiver at all: `helper()` must resolve through ordinary
        // scope-based resolution (a top-level function), unaffected by the
        // new implicit-receiver lookup finding nothing here.
        helper()
    }
}
