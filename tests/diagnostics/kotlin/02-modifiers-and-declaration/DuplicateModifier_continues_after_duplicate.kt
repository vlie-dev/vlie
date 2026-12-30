//! verdict: kotlinc 2.4.20 reject h=662328b620dace9f REPEATED_MODIFIER@2:6
open open class Repeated {
  // ^^^^ K02009 continues-after-duplicate
    val ok: Int = 1
}
