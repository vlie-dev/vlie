//! verdict: kotlinc 2.4.20 accept h=d9e9e37a18dbea54
//! tests: K06006 classifier-in-parentheses-is-a-qualifier
//! expect: none
class Foo

fun f() {
    val k = (Foo)::class
}
