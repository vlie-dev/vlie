//! tests: K01035 entries
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=45444592be74bcb5
// A declaration, a `for` header and a lambda parameter take the same entries.
@Target(AnnotationTarget.LOCAL_VARIABLE)
annotation class Mark

data class Two(val first: Int, val second: Int)

fun declarations(pair: Two) {
    val (value, out) = pair
    val (@Mark a, _) = pair
    val (b: Int, c,) = pair
    val (
        d,
        e: Int
    ) = pair
    println(value + out + a + b + c + d + e)
}

fun loops(pairs: List<Two>) {
    for ((value, out) in pairs) println(value + out)
    for ((@Mark a, _) in pairs) println(a)
    for ((b: Int, c,) in pairs) println(b + c)
    for ((
        d,
        e: Int
    ) in pairs) println(d + e)
}

val names: (Two) -> Int = { (value, out) -> value + out }
val annotated: (Two) -> Int = { (@Mark a, _) -> a }
val typed: (Two) -> Int = { (b: Int, c,) -> b + c }
val spread: (Two) -> Int = { (
    d,
    e: Int
) -> d + e }
