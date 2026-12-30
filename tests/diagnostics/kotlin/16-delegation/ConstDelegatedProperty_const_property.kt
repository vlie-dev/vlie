//! verdict: kotlinc 2.5.0 reject h=0a522a9192def2d0 DELEGATE_SPECIAL_FUNCTION_MISSING@5:22 CONST_VAL_WITH_DELEGATE@5:25
//! tests: K16011 const-property
class Cell

const val value: Int by Cell()
// The delegate-specific diagnostic owns this condition.
//~^^ K16006
//~^^^ K16011
