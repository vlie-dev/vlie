//! expect: none
interface A { fun a() }
interface B { fun b(): Int }

fun <T> g(t: T): Int where T : A, T : B = t.b()

fun <T> h(t: T): List<Int> where T : A, T : B = listOf(t).map { it.b() }

fun <T> k(t: T): Int where T : A, T : B {
    t.a()
    return t.let { it.a(); it.b() }
}
