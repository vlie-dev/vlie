//! expect: none
// Regression for the lambda-receiver-binding change (BuilderInferenceError
// prerequisites): a bare call inside an ordinary, non-builder lambda (no
// expected receiver at all) must keep resolving through normal lexical scope
// - the new lambda-receiver lookup must fall through cleanly when no
// receiver was ever bound for that lambda's scope.
fun helper(): Int = 1

fun <T> withPlain(action: () -> Unit) {
    action()
}

fun use() {
    withPlain {
        // No receiver at all: `helper()` must resolve through ordinary
        // scope-based resolution (a top-level function), unaffected by the
        // new implicit-receiver lookup finding nothing here.
        helper()
    }
}
