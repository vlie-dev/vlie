//! options: -Wextra
//! tests: K29006 untyped-setter-parameter
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=da17098e04b21b97
class Holder {
    var untyped: Boolean = true
        set(value) {
            field = !value
        }

    var plain: Double = 3.14
        private set

    var getterOnly: Int = 0
        get() = field + 1
}
