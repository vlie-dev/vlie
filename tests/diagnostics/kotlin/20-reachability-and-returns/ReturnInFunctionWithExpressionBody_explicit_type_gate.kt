//! language-version: 2.2
//! verdict: kotlinc 2.4.20 reject h=4ac2ead202b25d70 RETURN_IN_FUNCTION_WITH_EXPRESSION_BODY@4:15
fun f(flag: Boolean): Int =
    if (flag) return 5 else 0 //~ K20002 explicit-type-gate
