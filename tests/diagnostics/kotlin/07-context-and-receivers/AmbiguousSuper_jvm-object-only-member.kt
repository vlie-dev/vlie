//! tests: K07003 jvm-object-only-member
//! verdict: kotlinc 2.4.20 accept h=70456c4b1032a9e8
//! expect: none
// `Any` has no `notify`, so the superclass holds none and `I` is meant.
open class Base
interface I { fun notify(): String = "ok" }
class D : Base(), I {
    fun run(): String = super.notify()
}
