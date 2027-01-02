//! tests: K11003 constructor-function-callback-recovery
//! expect: none
//! verdict: kotlinc 2.5.0 accept h=74530303cd9fb10c
class Select(val callback: Int.() -> Int)
fun Select(callback: (Int, Int) -> Int): Int = 0
val x = Select { -> this }
val y = Select { a, b -> a + b }
