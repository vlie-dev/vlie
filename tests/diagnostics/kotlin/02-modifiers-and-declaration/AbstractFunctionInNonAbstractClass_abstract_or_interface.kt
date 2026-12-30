//! verdict: kotlinc 2.4.20 accept h=1d8b2f513613d60a
//! tests: K02022 abstract-or-interface
//! expect: none
abstract class Abs {
    abstract fun f()
}
interface Contract {
    abstract fun g()
}
