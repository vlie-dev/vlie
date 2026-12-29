//! verdict: kotlinc 2.4.20 reject h=400d1a1f05436624 UNRESOLVED_REFERENCE@8:7
//! tests: K06006 call
class Container {
    class Item
}

fun make(c: Container) {
    c.Item()
 // ^^^^^^^^ K06006
}
