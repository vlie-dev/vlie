//! verdict: kotlinc 2.4.20 accept h=e3a244ebb45d31d6
//! tests: K11003 factory-function-takes-trailing-lambda
//! expect: none
package p

class Thing {
    fun go(): Int = 1
}

class Item(val n: Int)

fun Item(a: Int = 0, block: () -> Unit): Thing = Thing()

fun trailing(): Int = Item { }.go()

fun afterArgument(): Int = Item(1) { }.go()
