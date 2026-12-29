//! verdict: kotlinc 2.4.20 accept h=df7eb50b6640beb5 REDUNDANT_MODIFIER@14:14 REDUNDANT_MODIFIER@15:12 INLINE_CLASS_DEPRECATED@25:1
//! expect: none
//! tests: K02010 class-only-exception
//! tests: K02010 warning-only-pair
//! tests: K02010 separate-modifiers
//! tests: K02009 single-modifier
interface Variance<in T, out R>
interface Envelope<T>
fun projection(a: Envelope<in Int>, b: Envelope<out Int>) = a
abstract class Base {
    private abstract class Abstracted
    private open class Opened
    private interface Contract
    abstract open fun redundant()
    sealed abstract class Redundant
    private inner class Held
}
data object Single
object Constants { private const val one = 1 }
open class Parent { open fun f() {} }
class Child : Parent() { final override fun f() {} }
inline fun run(crossinline first: () -> Unit, noinline second: () -> Unit) {}
@JvmInline
value class Wrapped(val x: Int)
inline class Legacy(val x: Int)
fun local() {
    class Bzz<in T>
}
