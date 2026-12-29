//! verdict: kotlinc 2.4.20 accept h=9aa424c116c3f3fb
//! tests: K00019 representable-subnormal
//! expect: none
val floatMax = 3.4028235e38F
val floatMin = 1.4e-45f
val doubleSubnormal = 1e-310
val doubleMin = 4.9e-324
val zero = 0.0f
val negativeZero = -0.0e-500F
val negativeFloatMin = -1.4e-45F
val beyondFloatMax = 3.5e38
