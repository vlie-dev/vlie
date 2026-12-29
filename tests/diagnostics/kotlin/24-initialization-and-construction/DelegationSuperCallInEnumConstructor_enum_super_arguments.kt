//! tests: K24003 enum-super-arguments
//! verdict: kotlinc 2.4.20 reject h=9c850da446e3ecb8 DELEGATION_SUPER_CALL_IN_ENUM_CONSTRUCTOR@6:45 PRIMARY_CONSTRUCTOR_DELEGATION_CALL_EXPECTED@6:45 ARGUMENT_TYPE_MISMATCH@6:51
enum class Planet(val mass: Double) {
    EARTH(5.97e24);

    constructor(m: Double, scale: Double) : super(m * scale) {}
                                         // ^^^^^^^^^^^^^^^^ K24003
                                         // ^^^^^^^^^^^^^^^^ K13019
}
