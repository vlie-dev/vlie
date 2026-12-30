//! tests: K06011 dependent-captured-enum-extension
//! expect: none
//! verdict: kotlinc 2.5.0 accept h=0c2b989e80d887e7
fun <G : Enum<G>, T : G> Enum<G>.select(): T = TODO()
fun <G : Enum<G>, T : G> Enum<G>.submit(vararg values: T): Unit = TODO()

fun <G : Enum<G>> withKnownType(value: Enum<G>): G {
    val selected = value.select()
    value.submit()
    return selected
}

fun withStar(value: Enum<*>): String {
    value.select()
    val selected = value.select()
    value.submit()
    return selected.name
}
