//! verdict: kotlinc 2.4.20 reject h=5022427b36d3f1b3 INITIALIZER_TYPE_MISMATCH@33:20 INITIALIZER_TYPE_MISMATCH@41:23
//! tests: K10003 extension-wins-over-an-enclosing-member-on-a-receiver
// A call on a receiver never means the enclosing class's own member of the
// name that takes no receiver, so it reaches the extension and no function
// here calls itself. A property of a function type with a receiver is one it
// can mean.
class Bar
class Baz {
    fun foo() = 1
}
fun Bar.foo() = 42
fun Int.f(): String = "extension"
object Holder {
    fun foo(bar: Bar) = bar.foo()
}
class Member {
    fun foo(baz: Baz) = baz.foo()
}
class Shadowing {
    fun f() = 42.f()
    val direct: String = 42.f()
    val through: String = f()
    fun foo() = Bar().foo()
}
class PropertyOfTheName {
    val f = f()
    fun f() = 42.f()
}
class OtherProperty {
    val f: Int = 1
    fun use() {
        val a: String = 42.f()
        val b: Int = 42.f()
                  // ^^^^^^ K08001 initializer-type
    }
}
class ReceiverProperty {
    val f: Int.() -> Int = { 1 }
    fun use() {
        val a: Int = 42.f()
        val b: String = 42.f()
                     // ^^^^^^ K08001 initializer-type
    }
}
