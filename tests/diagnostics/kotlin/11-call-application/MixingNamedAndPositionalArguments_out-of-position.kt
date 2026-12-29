//! tests: K11007 out-of-position
//! verdict: kotlinc 2.4.20 reject h=ff66fed9b83f1a9f MIXING_NAMED_AND_POSITIONAL_ARGUMENTS@17:21
fun plain(a: Int, b: Int = 1, c: Int = 2) {}
fun spread(a: Int, vararg rest: Int, last: Int = 1) {}
fun overloaded(a: Int) {}
fun overloaded(a: Int, b: String) {}
class Point(val x: Int, val y: Int)

fun calls() {
    plain(a = 1, 2)
    plain(a = 1, b = 2, 3)
    plain(1, b = 2, 3)
    overloaded(a = 1, "")
    Point(x = 1, 2)
    spread(a = 1, 2, 3)
    spread(a = 1, 2, 3, last = 4)
    plain(1, c = 2, 3) //~ K11007 out-of-position
}
