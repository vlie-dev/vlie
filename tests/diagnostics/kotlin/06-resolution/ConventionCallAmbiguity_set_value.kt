//! tests: K06015 set-value
//! verdict: kotlinc 2.4.20 reject h=f595ebde3b8366b2 DELEGATE_SPECIAL_FUNCTION_AMBIGUITY@16:11
interface Loggable
interface Cacheable

interface HasIntSetter {
    operator fun getValue(thisRef: Any?, property: Any?): Int
    operator fun setValue(thisRef: Loggable, property: Any?, value: Int)
}
interface HasStringSetter {
    operator fun setValue(thisRef: Cacheable, property: Any?, value: Int)
}
interface BothSetters : HasIntSetter, HasStringSetter

class Holder(val d: BothSetters) : Loggable, Cacheable {
    var v by d
          // ^ K06015
}
