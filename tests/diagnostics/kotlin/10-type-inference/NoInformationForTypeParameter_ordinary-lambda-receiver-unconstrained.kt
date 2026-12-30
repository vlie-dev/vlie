//! verdict: kotlinc 2.5.0 reject h=4d97053e2f7cfe35 CANNOT_INFER_PARAMETER_TYPE@16:5
//! tests: K10003 ordinary-lambda-receiver-unconstrained

// A bare call inside an ordinary, non-builder lambda without an expected
// receiver must resolve through normal lexical scope. Lambda receiver
// lookup falls through when no receiver was bound for the lambda.
// The independent inference error comes from the unused type parameter
// of withPlain, for which the call supplies no constraints.
fun helper(): Int = 1

fun <T> withPlain(action: () -> Unit) {
    action()
}

fun use() {
    withPlain { //~ K10003
        // No receiver at all: `helper()` must resolve through ordinary
        // scope-based resolution (a top-level function), unaffected by the
        // new implicit-receiver lookup finding nothing here.
        helper()
    }
}
