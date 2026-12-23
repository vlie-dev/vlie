//! language-version: 1.3
//! expect: none
fun add(a: Int, b: Int) = a + b
val sum = add(1, 2)
val pick = when (sum) { 1, 2 -> "low" else -> "high" }
val fn = { x: Int, y: Int -> x + y }
