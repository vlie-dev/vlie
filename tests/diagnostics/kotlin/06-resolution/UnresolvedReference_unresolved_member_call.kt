//! verdict: kotlinc 2.5.0 reject h=b1d8dbae517e38f8 UNRESOLVED_REFERENCE@6:7
//! tests: K06004 unresolved-member-call
class Box

fun f(b: Box) {
    b.doThing()
 // ^^^^^^^^^^^ K06004
}
