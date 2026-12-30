//! verdict: kotlinc 2.4.20 reject h=14374e17f597129a VAL_OR_VAR_ON_SECONDARY_CONSTRUCTOR_PARAMETER@3:17
class C {
    constructor(var z: Int) {}
             // ^^^ K02028 var-on-secondary-constructor-parameter
}
