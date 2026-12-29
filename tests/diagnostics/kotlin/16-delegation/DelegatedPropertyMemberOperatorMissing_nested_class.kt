//! verdict: kotlinc 2.4.20 reject h=78b5eceb75dec171 DELEGATE_SPECIAL_FUNCTION_MISSING@12:26 DELEGATE_SPECIAL_FUNCTION_MISSING@20:26
//! tests: K16007 nested-class
import kotlin.reflect.KProperty

class NoGet
class ReturnsItself {
    operator fun getValue(owner: Any?, property: KProperty<*>): Int = 1
    operator fun setValue(owner: Any?, property: KProperty<*>, value: Int): Int = value
}

class Outer {
    class Nested {
        val missing: Int by NoGet() //~ K16007
        // The result of `setValue` is free.
        var free: Int by ReturnsItself()
    }
}

fun local() {
    class Inner {
        val missing: Int by NoGet() //~ K16007
    }
}
