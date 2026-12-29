//! tests: K11002 implicit-and-local-constructors-are
//! verdict: kotlinc 2.4.20 accept h=252e7556987e5f1e
//! expect: none
package p

class Bare
class BareGen<T>
class Holder { class Nested }
annotation class Ann(val x: Int)

fun create() {
    class Loc(val a: Int, val b: Int = 0)
    val bare: Bare = Bare()
    val generic: BareGen<String> = BareGen<String>()
    val nested: Holder.Nested = Holder.Nested()
    val ann: Ann = Ann(1)
    val local: Loc = Loc(1)
    val named: Loc = Loc(b = 2, a = 1)
}
