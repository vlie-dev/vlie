//! tests: K14016 plain-interface
//! expect: none
interface Transform {
    fun <T> apply(x: T): T
}
