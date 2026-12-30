//! verdict: kotlinc 2.4.20 accept h=c58f2b16b688783c
//! tests: K10006 lambdas-beside-literals-and-invokes-are-typed
//! expect: none
// A lambda passed beside a literal, to a property's `invoke` or to an extension
// `invoke` takes its parameter types from the function called.
fun <T> test(a: T, b: (T) -> String): String = b(a)
class A {
    val b: B = B()
}
class B {
    operator fun invoke(f: (Int) -> Int): Int = f(1)
}
fun id(i: Int): Int = i
operator fun String.invoke(f: () -> Unit) = f()
fun calls(a: A, s: String) {
    test(1, { value -> value.toString() })
    test("a", { value -> value.length.toString() })
    id(a.b { x -> x + 14 })
    s { }
}
