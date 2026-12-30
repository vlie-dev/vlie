//! tests: K04001 exposure-in-namesake-nest
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=8486ff8432d6c52c
open class Outer {
    class Outer

    open class Nested {
        protected class Hidden

        protected fun own(h: Hidden) {}
    }
}
