//! options: -Wextra
//! tests: K29006 untyped-setter-parameter
//! expect: none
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
