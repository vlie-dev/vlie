//! verdict: kotlinc 2.4.20 reject h=bf04d9f062dc4515 VALUE_CLASS_NOT_FINAL@2:1 VALUE_CLASS_NOT_FINAL@4:1
open inline class D1(val x: Int)
//~^ K14022
abstract inline class D2(val x: Int)
//~^ K14022
