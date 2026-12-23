//! expect: none
//! verdict: kotlinc 2.4.20 accept h=95828388e334939e
// The arrow of a parameter's function type isn't the lambda's.
val one = { a: (Int) -> Unit -> a(1) }
val two = { a: (Int) -> Unit, b: Int -> a(b) }
val nested = { a: List<(Int) -> Unit>, b: ((Int) -> Int) -> Int -> a.size + b { it } }
