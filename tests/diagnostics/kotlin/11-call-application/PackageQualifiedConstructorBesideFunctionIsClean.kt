//! expect: none
package a.b

class Item(val n: Int) {
    fun go(): Int = n
}

class Thing {
    fun run(): Int = 1
}

fun Item(): Thing = Thing()

class Scope {
    class Item(val s: String, val t: String)

    fun construct(): Int = a.b.Item(1).go()

    fun call(): Int = a.b.Item().run()
}
