//! verdict: kotlinc 2.4.20 reject h=81f5c419143b4bb9 VAL_OR_VAR_ON_FUN_PARAMETER@2:7
fun f(val x: Int) {}
   // ^^^ K02028 val-on-function-parameter
