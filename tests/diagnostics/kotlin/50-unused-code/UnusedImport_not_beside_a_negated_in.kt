//! tests: K50001 not-beside-a-negated-in
// ===== file: lib/Lib.kt =====
package lib

class Bag

operator fun Bag.contains(item: Int): Boolean = item == 0

operator fun Bag.not(): Bag = this

// ===== file: app/Negation.kt =====
package app

import lib.Bag
import lib.not

fun negated(bag: Bag): Bag = !(bag)

// ===== file: app/NegatedIn.kt =====
package app

import lib.Bag
import lib.contains
import lib.not
//~^ K50001

// `!in` is one operator, which calls `contains` alone.
fun outside(item: Int, bag: Bag): Boolean = item !in (bag)

fun choose(item: Int, bag: Bag): Int = when (item) {
    !in (bag) -> 1
    else -> 2
}
