//! verdict: kotlinc 2.5.0 reject h=c67f0e7dc492e54c VAL_OR_VAR_ON_FUN_PARAMETER@2:13 VAL_OR_VAR_ON_FUN_PARAMETER@2:25
val f = fun(val x: Int, var y: String) {
         // ^^^ K02028 val-or-var-on-anonymous-function-parameter
                     // ^^^ K02028 val-or-var-on-anonymous-function-parameter
    val a = x
    val b = y
}
