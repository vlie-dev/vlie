//! expect: none
// The Int target probes a generic candidate before overload selection.
class GenericFirst {
    fun <T> f(b: Boolean, t: T) = acceptInt(this.f(1, 2))
    fun f(i: Int, j: Int): Int = i
    fun acceptInt(x: Int): Int = x
}

class GenericLast {
    fun f(i: Int, j: Int): Int = i
    fun <T> f(b: Boolean, t: T) = acceptInt(this.f(1, 2))
    fun acceptInt(x: Int): Int = x
}
