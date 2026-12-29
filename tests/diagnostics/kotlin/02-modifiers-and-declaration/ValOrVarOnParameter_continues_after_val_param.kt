//! verdict: kotlinc 2.4.20 reject h=a4132f9a6d98e637 VAL_OR_VAR_ON_FUN_PARAMETER@2:7
fun f(val x: Int): Int = x + 1
   // ^^^ K02028 continues-after-val-param
