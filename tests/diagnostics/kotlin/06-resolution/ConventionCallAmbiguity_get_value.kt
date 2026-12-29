//! tests: K06015 get-value
//! verdict: kotlinc 2.4.20 reject h=297db79ae2ba5dd3 DELEGATE_SPECIAL_FUNCTION_AMBIGUITY@15:11
interface Loggable
interface Cacheable

interface HasIntGetter {
    operator fun getValue(thisRef: Loggable, property: Any?): Int
}
interface HasStringGetter {
    operator fun getValue(thisRef: Cacheable, property: Any?): Int
}
interface BothGetters : HasIntGetter, HasStringGetter

class Holder(val d: BothGetters) : Loggable, Cacheable {
    val v by d
          // ^ K06015
}
