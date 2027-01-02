//! expect: none
//! verdict: kotlinc 2.5.0 accept h=440c4f63b2625b5b
package sample

class AliasTarget
typealias Clash = AliasTarget

class Outer {
    class Clash

    inner class Inner {
        fun make(): Outer.Clash = Clash()
    }
}
