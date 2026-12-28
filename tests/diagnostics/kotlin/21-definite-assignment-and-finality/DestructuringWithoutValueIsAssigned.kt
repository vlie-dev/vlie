//! at: K02025@6:5 K02025@8:5 K01073@8:16
//! verdict: kotlinc 2.4.20 reject h=956222dbc3a09653 INITIALIZER_REQUIRED_FOR_DESTRUCTURING_DECLARATION@6:5 INITIALIZER_REQUIRED_FOR_DESTRUCTURING_DECLARATION@8:5 SYNTAX@8:16 UNINITIALIZED_VARIABLE@11:13
// A component gets its value from its declaration, so a missing one is the
// error of the declaration and not of each read.
fun f(pair: Pair<Int, Int>) {
    val (a, b)
    println(a + b)
    val (c, d) field = pair
    println(c + d)
    val e: Int
    println(e) //~ K21001 local-without-value
}
