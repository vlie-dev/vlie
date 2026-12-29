//! verdict: kotlinc 2.4.20 reject h=2618a48c32abcc2f CONFLICTING_OVERLOADS@5:5 CONFLICTING_OVERLOADS@6:5
class Item

class Registry {
    fun add(a: Item): Int = 0 //~ K05003 in-class
    fun add(b: Item): Int = 1
     // ^^^ K05003 in-class
}
