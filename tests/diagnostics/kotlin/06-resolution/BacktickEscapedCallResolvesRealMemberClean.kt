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
              // ^^^^^^^^^ K06004
}
