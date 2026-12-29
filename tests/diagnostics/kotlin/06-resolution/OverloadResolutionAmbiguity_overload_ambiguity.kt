//! verdict: kotlinc 2.4.20 reject h=4382f6e654ed37d8 OVERLOAD_RESOLUTION_AMBIGUITY@11:5
//! tests: K06008 overload-ambiguity
interface A
interface B
class C : A, B

fun p(x: A) {}
fun p(x: B) {}

fun call(c: C) {
    p(c)
 // ^^^^ K06008
}
