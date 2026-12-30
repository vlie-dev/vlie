//! verdict: kotlinc 2.4.20 reject h=ee3ab4373f862b77 WRONG_MODIFIER_TARGET@3:10
fun f(xs: List<Int>) {
    for (private x in xs) {}
      // ^^^^^^^ K02006 modifier-on-loop-var
}
