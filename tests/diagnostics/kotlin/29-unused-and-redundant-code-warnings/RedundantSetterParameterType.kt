//! options: -Wextra
class Holder {
    var count: Int = 1
        set(value: Int) { //~ K29006 typed-setter-parameter
            field = value - 1
        }

    var inferred = ""
        set(value: String) { //~ K29006 typed-setter-parameter
            field = "$value "
        }

    var wrapped: Int = 0
        set(value: (Int)) { //~ K29006 typed-setter-parameter
            field = value
        }

    @Suppress("REDUNDANT_SETTER_PARAMETER_TYPE")
    var suppressed: Long = 0L
        set(value: Long) {
            field = value
        }
}
