//! tests: K06008 constructor-beside-function-of-its-name
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=d114b07e8f4850b5
// A class's constructors are candidates beside the functions of its name.
class A<T> { fun size(): Int = 0 }
class Foo<T>(val i: Int)
fun <E> Foo(c: A<E>) {
    val explicit = Foo<E>(c.size())
    val variable: Foo<E> = Foo(c.size())
    val number: Foo<Int> = Foo(c.size())
}
class P(val n: Int)
fun P(s: String): P = P(s.length)
val constructed: Int = P(1).n
val called: Int = P("a").n
