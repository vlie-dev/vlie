//! tests: K10004 inference-cause-incompatible-bounds
//! verdict: kotlinc 2.4.20 reject h=a7baa015a82e6f9e ARGUMENT_TYPE_MISMATCH@11:13
class Alpha
class Beta
class Box<U>

fun <X> pair(p: Box<X>, q: Box<X>) {}

fun test(a: Box<Alpha>, b: Box<Beta>) {
    pair(a, a)
    pair(a, b)
 // ^^^^^^^^^^ K10004
}
