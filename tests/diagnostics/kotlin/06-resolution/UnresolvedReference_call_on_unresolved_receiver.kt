//! verdict: kotlinc 2.4.20 reject h=80c9369e1d13d524 UNRESOLVED_REFERENCE@6:13 UNRESOLVED_REFERENCE@10:5
//! tests: K06004 call-on-unresolved-receiver
// A call on a receiver that didn't resolve reports the receiver alone, as
// kotlinc does: its unknown type can't show that the callee is missing.
fun chain() {
    val x = missing()
//          ^^^^^^^ K06004
    x.foo()
    x.foo().bar()
    Nope.baz()
//  ^^^^ K06004
}
