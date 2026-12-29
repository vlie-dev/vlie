//! verdict: kotlinc 2.4.20 reject h=995486e062ff881d DELEGATE_SPECIAL_FUNCTION_MISSING@4:22 CONST_VAL_WITH_DELEGATE@4:25
//! tests: K16011 const-property
class Cell

const val value: Int by Cell()
//~^ K02013
//~^^ K16006
                  // ^^^^^^^^^ K16011
