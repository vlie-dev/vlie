//! verdict: kotlinc 2.4.20 reject h=8bf8b4ed2f7c9199 MULTIPLE_VARARG_PARAMETERS@2:7 MULTIPLE_VARARG_PARAMETERS@2:23
fun f(vararg xs: Int, vararg ys: String) {}
                   // ^^^^^^^^^^^^^^^^^ K02023 in-function
