//! verdict: kotlinc 2.4.20 reject h=d313724d4887807e SYNTAX@3:30 SYNTAX@3:30 SYNTAX@5:40 SYNTAX@5:40
// A `where` clause names a bound for each type parameter it lists.
fun <T> only(x: T) where T : {} //~ K01047 missing-bound

fun <T, U> first(x: T, y: U) where T : , U : Any {} //~ K01047 missing-bound
