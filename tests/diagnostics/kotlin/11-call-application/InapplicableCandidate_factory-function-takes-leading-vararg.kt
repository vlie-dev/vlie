//! verdict: kotlinc 2.4.20 accept h=650a7736d6b1c843
//! tests: K11003 factory-function-takes-leading-vararg
//! expect: none
package p

class Thing {
    fun go(): Int = 1
}

class Row(val n: Int)

fun Row(vararg xs: Int, tag: String): Thing = Thing()

fun several(): Int = Row(1, 2, 3, tag = "a").go()

fun none(): Int = Row(tag = "a").go()
