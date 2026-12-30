//! language-version: 2.4
//! tests: K27018 stable-source-below-25
//! verdict: kotlinc 2.5.0 reject h=88f3757ba2c9a625 UNSUPPORTED_FEATURE@9:6 UNSUPPORTED_FEATURE@10:9 UNSUPPORTED_FEATURE@12:11 UNSUPPORTED_FEATURE@15:10 UNSUPPORTED_FEATURE@18:23 UNSUPPORTED_FEATURE@19:22
data class Point(val x: Int, val y: Int)

fun consume(block: (Point) -> Int): Int = block(Point(1, 2))

fun f(p: Point, points: List<Point>): Int {
    (val a = x) = p //~ K27018 full-form-local-val
    val [b, c] = p //~ K27018 bracket-form-local
    var sum = a + b + c
    for ((val d = x) in points) { //~ K27018 full-form-for
        sum += d
    }
    for ([e, f] in points) { //~ K27018 bracket-form-for
        sum += e + f
    }
    sum += consume { (val g = x) -> g } //~ K27018 full-form-lambda
    sum += consume { [h, i] -> h + i } //~ K27018 bracket-form-lambda
    return sum
}
