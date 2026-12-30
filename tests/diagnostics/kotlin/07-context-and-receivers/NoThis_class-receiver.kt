//! verdict: kotlinc 2.5.0 accept h=0e6512f5cce73a02
//! tests: K07001 class-receiver
//! expect: none
class A {
    val self: A = this
}
