//! tests: K11003 generic-call-callable-ref-joint-output-solve
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=95b2edc73c6e8bbe
fun number(): Int = 1
fun anyToInt(x: Any): Int = x.hashCode()

fun <T> consume(a: T, f: () -> T): T = f()
fun <T> transform(a: T, f: (T) -> T): T = f(a)
fun <T, R> applyRef(x: T, f: (T) -> R): R = f(x)

fun caller(): Int {
    val joined: Any = consume("text", ::number)
    val transformed: Any = transform("text", ::anyToInt)
    val unbound: Int = applyRef("abc", String::length)
    return joined.hashCode() + transformed.hashCode() + unbound
}
