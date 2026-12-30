//! tests: K04002 extension-beside-hidden-member
//! expect: none
//! verdict: kotlinc 2.5.0 accept h=ec04594f2f8a77fa RETURN_VALUE_NOT_USED@38:5
// A read takes the extension property in scope before a member that it can't
// reach. A subclass has no private member of its superclass, even in the body
// of that class, and the type of such a member isn't read: `seed` depends on
// `size`.
open class Base(start: Int) {
    private val seed = start + size(derivedValue())
    protected val shared = 1

    private fun local() = 1

    fun size(derived: Derived) = derived.seed.length

    fun called(derived: Derived): Int = derived.local().length

    fun own(base: Base): Int = base.seed + base.local()
}

class Derived(start: Int) : Base(start)

val Base.seed: String
    get() = "seed"

var Base.shared: String
    get() = "shared"
    set(value) {}

fun Base.local(): String = "local"

fun written(base: Base): Int = base.seed.length + base.shared.length

fun Base.bare(): Int = seed.length + shared.length

fun assigned(base: Base) {
    base.shared = "text"
    with(base) {
        shared = "text"
        shared.length
    }
}

private fun derivedValue(): Derived = error("fixture value")
