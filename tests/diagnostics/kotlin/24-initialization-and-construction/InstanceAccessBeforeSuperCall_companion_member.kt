//! tests: K24005 companion-member
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=a0be4a4bfec06968
open class Base(val x: Int)
class Child : Base(seed) { companion object { val seed = 1 } }
