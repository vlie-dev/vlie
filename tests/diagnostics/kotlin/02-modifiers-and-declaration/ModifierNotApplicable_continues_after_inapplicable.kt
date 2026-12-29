//! verdict: kotlinc 2.4.20 reject h=f4fb3d90d50c2e20 WRONG_MODIFIER_TARGET@2:1
const fun badConst(): Int = 1 //~ K02011 continues-after-inapplicable
val ok: Int = badConst()
