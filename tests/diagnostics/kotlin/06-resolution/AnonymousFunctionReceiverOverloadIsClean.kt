//! verdict: kotlinc 2.5.0 accept h=51bba7d1bf110ef8
//! tests: K06008 anonymous-function-receiver-overload
//! tests: K11003 anonymous-function-receiver-overload
//! expect: none
fun select(callback: Int.() -> Int): Int = 0
fun select(callback: (Int, Int) -> Int): String = "pair"
val plain: Int = select(fun(value: Int): Int { return value })
val extended: Int = select(fun Int.(): Int { return this })
