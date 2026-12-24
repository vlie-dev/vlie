//! tests: K50001 delegate-and-construct
// ===== file: lib/Ops.kt =====
package lib

import kotlin.reflect.KProperty

class State(var v: Int)

class Pair2(val a: Int, val b: Int)

class Bag

class Cursor

operator fun State.getValue(thisRef: Any?, property: KProperty<*>): Int = v

operator fun State.setValue(thisRef: Any?, property: KProperty<*>, value: Int) {
    v = value
}

operator fun Pair2.component1(): Int = a

operator fun Pair2.component2(): Int = b

operator fun Pair2.component3(): Int = a

operator fun Bag.iterator(): Cursor = Cursor()

operator fun Cursor.hasNext(): Boolean = false

operator fun Cursor.next(): Int = 0

// ===== file: app/Use.kt =====
package app

import lib.Bag
import lib.Pair2
import lib.State
import lib.component1
import lib.component2
import lib.component3
//~^ K50001
import lib.getValue
import lib.setValue
import lib.hasNext
import lib.iterator
import lib.next

var shared: Int by State(1)

fun use(pair: Pair2, bag: Bag): Int {
    var local: Int by State(2)
    local = 3
    val (x, y) = pair
    var total = x + y + local + shared
    for (item in bag) {
        total += item
    }
    return total
}
