//! expect: none
annotation class Tag

class Outer {
    annotation class Inner

    @JvmInline
    value class Wrapped(val v: Int)
}
