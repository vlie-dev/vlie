//! verdict: kotlinc 2.4.20 reject h=35a53f7a5f6fffdb NO_COMPANION_OBJECT@6:13
//! tests: K06009 classifier-as-local-value
class Foo

fun f() {
    val x = Foo
         // ^^^ K06009
}
