//! verdict: kotlinc 2.5.0 reject h=e3653e9f18e72db7 VAL_OR_VAR_ON_FUN_PARAMETER@2:13 INITIALIZER_TYPE_MISMATCH@7:14
val f = fun(val x: Int): Int {
         // ^^^ K02028 continues-after-anonymous-fun-val-param
    return x + 1
}

val bad: Int = "text" //~ K08001
