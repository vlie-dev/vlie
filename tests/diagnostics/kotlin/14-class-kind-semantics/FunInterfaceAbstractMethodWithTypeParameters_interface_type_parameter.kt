//! tests: K14016 interface-type-parameter
//! expect: none
fun interface Transform<T> {
    fun apply(x: T): T
}
