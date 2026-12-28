//! language-version: 2.4
//! options: -Xname-based-destructuring=only-syntax
//! expect: none
//! tests: K27018 opt-in-below-25
//! verdict: kotlinc 2.4.20 accept h=65d38fa239b10718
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
