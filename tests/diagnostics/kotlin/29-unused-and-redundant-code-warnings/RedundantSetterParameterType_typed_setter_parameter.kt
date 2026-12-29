//! tests: K29006 parenthesized-parameter-type
//! tests: K29006 inferred-property-type
//! tests: K29006 explicit-property-type
//! tests: K29006 suppressed
//! options: -Wextra
//! verdict: kotlinc 2.4.20 accept h=cd5afa2512c1638c REDUNDANT_SETTER_PARAMETER_TYPE@9:20 REDUNDANT_SETTER_PARAMETER_TYPE@14:20 REDUNDANT_SETTER_PARAMETER_TYPE@19:20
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
