//! verdict: kotlinc 2.4.20 reject h=352dd74e539ce5ce MULTIPLE_VARARG_PARAMETERS@2:9 MULTIPLE_VARARG_PARAMETERS@2:29
class C(vararg val xs: Int, vararg val ys: String)
                         // ^^^^^^^^^^^^^^^^^^^^^ K02023 in-primary-constructor
