//! verdict: kotlinc 2.4.20 reject h=cab2757a4079de39 VALUE_PARAMETER_WITHOUT_EXPLICIT_TYPE@4:15 VALUE_PARAMETER_WITHOUT_EXPLICIT_TYPE@4:18
//! tests: K10006 untyped-multiple-lambda-parameters
fun useDeferredMulti() {
    val g = { a, b -> a }
           // ^ K10006
              // ^ K10006
}
