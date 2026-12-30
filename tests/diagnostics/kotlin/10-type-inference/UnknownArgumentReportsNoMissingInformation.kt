//! tests: K10003 unknown-argument-beside-overload
//! verdict: kotlinc 2.5.0 reject h=b33f3c72ac17b790 CANNOT_INFER_PARAMETER_TYPE@32:5
// An argument whose type isn't known fits both overloads of `property`, so
// the one without a bound for `T` may not be the one the call means. With
// known arguments, a `T` that nothing names is still reported.
interface Holder<out T : Holder<T>> {
    fun add(text: String): T
}

class Owner : Holder<Owner> {
    override fun add(text: String): Owner = this
}

class Kind

enum class Flag { OPEN, CLOSED }

class Context(val kind: Kind)

fun <T> Holder<*>.property(name: String, vararg flags: Flag, block: () -> Unit) = add(name)

fun <T : Holder<T>> T.property(name: String, kind: Kind, vararg flags: Flag, block: () -> Unit) = add(name)

context(context: Context)
fun Owner.fill() {
    property("first", context.kind, Flag.OPEN) {}
    this.property("second", context.kind) {}
    property<Int>("third", Flag.CLOSED) {}
}

fun Owner.fillWith(context: Context) {
    property("second", Flag.OPEN) {}
 // ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^ K10003 unknown-argument-beside-overload
    property("first", context.kind, Flag.OPEN) {}
}
