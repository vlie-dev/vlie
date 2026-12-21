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
