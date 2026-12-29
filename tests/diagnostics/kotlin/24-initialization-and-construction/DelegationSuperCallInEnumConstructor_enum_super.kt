//! tests: K24003 enum-super
//! tests: K24003 report-once
//! verdict: kotlinc 2.4.20 reject h=43f27f5fa60b2129 DELEGATION_SUPER_CALL_IN_ENUM_CONSTRUCTOR@7:21 PRIMARY_CONSTRUCTOR_DELEGATION_CALL_EXPECTED@7:21
enum class Color(val rgb: Int) {
    RED(0xFF0000);

    constructor() : super()
                 // ^^^^^^^ K24003
                 // ^^^^^^^ K13019
}
