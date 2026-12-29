//! language-version: 2.5
//! expect: none
//! tests: K27018 stable-at-25
//! verdict: kotlinc 2.4.20 accept h=321521540b1e5acb
data class Point(val x: Int, val y: Int)

fun consume(block: (Point) -> Int): Int = block(Point(1, 2))

fun f(p: Point, points: List<Point>): Int {
    (val a = x) = p
    val [b, c] = p
    var sum = a + b + c
    for ((val d = x) in points) {
        sum += d
    }
    for ([e, f] in points) {
        sum += e + f
    }
    sum += consume { (val g = x) -> g }
    sum += consume { [h, i] -> h + i }
    return sum
}
