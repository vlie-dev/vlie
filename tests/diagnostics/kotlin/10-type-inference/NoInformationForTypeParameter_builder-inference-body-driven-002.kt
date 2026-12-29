//! verdict: kotlinc 2.4.20 accept h=2c757ee8642bfedc
//! tests: K10003 builder-inference-body-driven-002
//! expect: none
// Body-driven builder inference with two calls against the postponed
// receiver inside the same lambda body: the solved type is the LUB of every
// binding the body's own calls contributed, not just the first.
open class Animal
class Dog : Animal()
class Cat : Animal()

class Box<T> {
    fun set(item: T) {}
}

fun <T> build(block: Box<T>.() -> Unit): Box<T> {
    val b = Box<T>()
    b.block()
    return b
}

fun use() {
    val result = build {
        set(Dog())
        set(Cat())
    }
}
