//! verdict: kotlinc 2.4.20 accept h=d3ecede772a91825
//! tests: K06004 val-initializer-does-not-see-own-binding
//! expect: none
// Unlike Java's `int x = x;` (JLS §6.3: a local's scope begins at its own
// declarator), Kotlin's `val mock = mock(1)` must call the outer top-level
// function `mock`, not resolve to the local `mock` being declared — with no
// other `mock` in scope, that local reading itself would be an unresolved
// reference, not a legal self-reference. Every local of a Kotlin block once
// shared one flat scope regardless of where it was declared, so the RHS
// resolved `mock` to the not-yet-initialized local instead of the top-level
// function — mockito's own `val mock = mock(SomeType::class.java)` idiom,
// in every test method using it.
fun mock(x: Int): Int = x

fun test() {
    val mock = mock(1)
    val y = mock + 1
}
