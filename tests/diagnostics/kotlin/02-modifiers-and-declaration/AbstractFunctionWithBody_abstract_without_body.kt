//! verdict: kotlinc 2.5.0 accept h=5bfb359586396d9c
//! tests: K02020 abstract-without-body
//! expect: none
abstract class Base {
    abstract fun f()
    fun g(): Int = 1
}
