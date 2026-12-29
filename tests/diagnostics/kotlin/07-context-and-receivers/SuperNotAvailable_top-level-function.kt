//! verdict: kotlinc 2.4.20 reject h=77982022705d1ab3 SUPER_NOT_AVAILABLE@3:11
//! tests: K07002 top-level-function
fun f() = super.toString()
       // ^^^^^ K07002
