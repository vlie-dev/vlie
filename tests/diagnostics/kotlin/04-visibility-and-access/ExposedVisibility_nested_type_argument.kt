//! verdict: kotlinc 2.4.20 reject h=a3b941d683dc7b67 EXPOSED_FUNCTION_RETURN_TYPE@5:5 EXPOSED_PARAMETER_TYPE@5:11
//! tests: K04001 nested-type-argument
private class Element

fun items(xs: List<Element>): List<Element> = xs
                // ^^^^^^^ K04001
                                // ^^^^^^^ K04001
