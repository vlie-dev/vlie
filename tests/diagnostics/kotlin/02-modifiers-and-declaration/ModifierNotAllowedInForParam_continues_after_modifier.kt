//! verdict: kotlinc 2.4.20 reject h=ed3d60b2f3016c7f WRONG_MODIFIER_TARGET@3:10
fun f(xs: List<Int>): Int {
    for (private x in xs) {}
      // ^^^^^^^ K02006 continues-after-modifier
    return xs.size
}
