//! verdict: kotlinc 2.4.20 accept h=cb1f2016c3f63ca1
//! tests: K11002 package-qualified-constructor-beside-function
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
