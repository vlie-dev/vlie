//! tests: K06011 library-extension-double-extrema
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=a55fcfd8d29abb5a
fun maxOfDoubles(): Double = listOf(1.0, 2.0).max()
fun minOfDoubles(): Double = listOf(1.0, 2.0).min()
fun maxOrNullOfDoubles(): Double? = listOf(1.0, 2.0).maxOrNull()
fun minOrNullOfDoubles(): Double? = listOf(1.0, 2.0).minOrNull()
