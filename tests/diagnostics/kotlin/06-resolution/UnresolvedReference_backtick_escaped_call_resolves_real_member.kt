//! verdict: kotlinc 2.4.20 accept h=1d613f3595a22d31
//! tests: K06004 backtick-escaped-call-resolves-real-member
//! expect: none
// Kotlin's backtick escaping (`` `when` ``, needed to reference a name that
// collides with a keyword) does not change the identifier itself — it is
// purely syntax. The lexer keeps the backticks as part of the raw token
// text, so an unstripped identifier never matched the plain (never
// backticked) declaration it named: mockito's own `` `when`(...) ``/
// `` `verify`(...) `` calls into `org.mockito.Mockito` reported unresolved
// on every use.
fun `when`(x: Int): Int = x

fun test() {
    val result = `when`(1)
}
