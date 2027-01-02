//! verdict: kotlinc 2.5.0 reject h=9e9855d0f955985f UNRESOLVED_REFERENCE@4:24
//! tests: K06004 destructured-lambda-synthetic-parameter
fun missing(): (Pair<Int, Int>) -> Unit = {
    (first, second) -> `$destructured0` //~ K06004
    Unit
}

fun visible(`$destructured0`: String): (Pair<Int, Int>) -> String =
    { (first, second) -> `$destructured0` }
