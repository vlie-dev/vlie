//! tests: K06011 library-extension-int-extrema
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=e4893d7bfc63ea5c
fun maxOfInts(): Int = listOf(1, 2).max()
fun minOfInts(): Int = listOf(1, 2).min()
fun maxOrNullOfInts() = listOf(1, 2).maxOrNull()
fun minOrNullOfInts() = listOf(1, 2).minOrNull()
