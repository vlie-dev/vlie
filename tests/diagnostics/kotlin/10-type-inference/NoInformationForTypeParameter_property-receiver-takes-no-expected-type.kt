//! tests: K10003 property-receiver-takes-no-expected-type
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=5bddd758769d88cd
// The receiver of a property access is inferred on its own: the type expected
// of the property says nothing about the receiver's type arguments.
class Sink<in T>

fun <A> from(sink: Sink<A>): A = TODO()

val sink: Sink<String> = Sink()
val top: Int = from(sink).length

fun expressionBody(): Int = from(sink).length

fun local() {
    val x: Int = from(sink).length
}
