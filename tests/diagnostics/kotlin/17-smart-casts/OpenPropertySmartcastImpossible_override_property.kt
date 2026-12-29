//! tests: K17004 final-override
//! verdict: kotlinc 2.4.20 reject h=19b5c774be0317a6 SMARTCAST_IMPOSSIBLE@21:37 SMARTCAST_IMPOSSIBLE@23:34
// An `override` property is open in a class that can be subclassed, unless it
// is `final`, and final in a final class.
open class Base
class Sub : Base() {
    fun only(): Int = 1
}

abstract class A {
    abstract val p: Any
    abstract val b: Base
}

class Final(override val p: Any, override val b: Base) : A() {
    fun f(): Int = if (p is String) p.length else 0
    fun g(): Int = if (b is Sub) b.only() else 0
}

open class Open(override val p: Any, override val b: Base) : A() {
    fun f(): Int = if (p is String) p.length else 0
                                 // ^ K17004 override-property
    fun g(): Int = if (b is Sub) b.only() else 0
                              // ^ K17004 override-property
}

open class Closed(final override val p: Any, final override val b: Base) : A() {
    fun f(): Int = if (p is String) p.length else 0
    fun g(): Int = if (b is Sub) b.only() else 0
}
