//! verdict: kotlinc 2.5.0 reject h=f7b5acbf67ce1f92 VALUE_PARAMETER_WITHOUT_EXPLICIT_TYPE@4:22 VALUE_PARAMETER_WITHOUT_EXPLICIT_TYPE@4:40
//! tests: K10006 backticked-dollar-parameter
fun untyped() {
    val deferred = { `$destructured0`, other -> `$destructured0` }
                  // ^ K10006
                                    // ^ K10006
    val known: (Int) -> Int = { `$destructured0` -> `$destructured0` }
}
