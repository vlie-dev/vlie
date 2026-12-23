//! verdict: kotlinc 2.4.20 reject h=235b5493eb622632 INVISIBLE_SETTER@15:9 INVISIBLE_SETTER@19:7 INVISIBLE_SETTER@20:7 INVISIBLE_SETTER@21:9 INVISIBLE_SETTER@22:14 INVISIBLE_SETTER@23:8 INVISIBLE_SETTER@24:7
open class Counter {
    var count: Int = 0
        private set
    var step: Int = 1
        protected set
    var items: MutableList<Int> = mutableListOf()
        private set
    fun next(): Counter { count += step; return this }
    companion object { fun reset(c: Counter) { c.count = 0 } }
}
class Sub : Counter() {
    fun change() {
        step = 2
        count = 2 //~ K04003 bare-name-in-a-subclass
    }
}
fun use(c: Counter, n: Counter?) {
    c.count += 1 //~ K04003 compound
    c.count++ //~ K04003 increment
    --c.count //~ K04003 prefix-decrement
    c.next().count = 1 //~ K04003 inferred-receiver
    n?.count = 1 //~ K04003 safe-call
    c.step = 3 //~ K04003 protected
    c.items.add(1)
    println(c.count + c.step)
}
