//! verdict: kotlinc 2.5.0 reject h=2d423fbf1fb03773 MULTIPLE_VARARG_PARAMETERS@2:7 MULTIPLE_VARARG_PARAMETERS@2:23
fun f(vararg xs: Int, vararg ys: String): Int = xs.size + ys.size
                   // ^^^^^^^^^^^^^^^^^ K02023 continues-after-extra-vararg
