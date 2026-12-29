//! verdict: kotlinc 2.4.20 reject h=dee781db718e9625 VALUE_PARAMETER_WITHOUT_EXPLICIT_TYPE@4:15
//! tests: K10006 untyped-local-lambda
fun useDeferred() {
    val f = { x -> x }
           // ^ K10006
}
