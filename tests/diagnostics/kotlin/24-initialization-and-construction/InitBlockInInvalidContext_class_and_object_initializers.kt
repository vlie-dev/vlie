//! tests: K24001 class-and-object-initializers
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=9e68682c80154d84
class C {
    init {}
    companion object { init {} }
}
object O { init {} }
fun anonymous(): Any = object { init {} }
