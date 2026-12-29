//! expect: none
//! verdict: kotlinc 2.4.20 accept h=da37fae4c83111d7
//! tests: K12004 when-branches-in-order
// A subjectless `when` tests its branch conditions in order: a branch sees
// each condition before it fail, and the code after a `when` whose branches
// all leave sees every condition fail. A subject `when` narrows the subject
// by `null` and `is` branches the same way.
fun successive(x: Any, n: String?): Int = when {
    x !is String -> 0
    n == null -> x.length
    else -> x.length + n.length
}

fun afterLeavingBranches(n: String?): Int {
    when {
        n == null -> return 0
        n.isEmpty() -> return 1
    }
    return n.length
}

fun subject(x: Any?): Int = when (x) {
    null -> 0
    is String -> x.length
    is List<*> -> x.size
    else -> x.hashCode()
}
