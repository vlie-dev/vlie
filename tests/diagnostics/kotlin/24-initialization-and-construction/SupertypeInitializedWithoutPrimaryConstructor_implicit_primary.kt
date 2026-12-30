//! tests: K24004 implicit-primary
//! expect: none
//! verdict: kotlinc 2.5.0 accept h=bc304572cd53c849
open class Base(val n: Int)

class D : Base(1)
