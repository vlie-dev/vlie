//! verdict: kotlinc 2.4.20 reject h=c63bff5c50f630ba INCOMPATIBLE_MODIFIERS@2:1 INCOMPATIBLE_MODIFIERS@2:6
open final class Bad { //~ K02010 continues-after-conflict
  // ^^^^^ K02010 continues-after-conflict
    val ok: Int = 1
}
