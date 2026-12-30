//! verdict: kotlinc 2.4.20 accept h=8f83e8feb0eb70e2
//! tests: K11002 constructor-beside-factory-function
//! expect: none
package p

class Item(val child: Int, val label: String? = null)

fun Item(child: Int, other: Boolean, mode: Int): Item =
    Item(child = child, label = if (other) "a" else "b")

fun positional(): Item = Item(1, "a")

fun factory(): Item = Item(1, true, 2)

class Pair2(val first: Int, val second: String)

fun Pair2(first: Int, second: Int): Pair2 = Pair2(first, "b")
