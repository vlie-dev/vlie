//! tests: K24005 object-header
//! tests: K24005 object-outer-name
//! verdict: kotlinc 2.5.0 reject h=061b4b6a66a2207e INSTANCE_ACCESS_BEFORE_SUPER_CALL@8:22
open class Base(val n: Int)

val outer = 1

object Single : Base(own) {
                  // ^^^ K24005 object-header
    val own = 1
}

object Other : Base(outer) {
    val outer = 2
}
