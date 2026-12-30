//! language-version: 2.4
//! expect: none
//! tests: K27018 short-and-positional-near-miss
//! verdict: kotlinc 2.5.0 reject h=83e0f662fd9601ec UNSUPPORTED_FEATURE@8:12
data class Point(val x: Int, val y: Int)

fun f(p: Point): Int {
    val (a = x) = p
    val (b, c) = p
    return a + b + c
}
