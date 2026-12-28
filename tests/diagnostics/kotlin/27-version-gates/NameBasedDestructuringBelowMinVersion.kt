//! language-version: 2.4
//! verdict: kotlinc 2.4.20 reject h=bb3132592f67a97e UNSUPPORTED_FEATURE@9:9 UNSUPPORTED_FEATURE@10:9 UNSUPPORTED_FEATURE@12:9 UNSUPPORTED_FEATURE@14:11 UNSUPPORTED_FEATURE@17:10 UNSUPPORTED_FEATURE@20:23 UNSUPPORTED_FEATURE@21:22
data class Point(val x: Int, val y: Int)

fun consume(block: (Point) -> Int): Int = block(Point(1, 2))

fun f(p: Point, points: List<Point>): Int {
    (
        val a = x, //~ K27018 full-form-local-val
        var b = y, //~ K27018 full-form-local-var
    ) = p
    val [c, d] = p //~ K27018 bracket-form-local
    var sum = a + b + c + d
    for ((val e = x) in points) { //~ K27018 full-form-for
        sum += e
    }
    for ([g, h] in points) { //~ K27018 bracket-form-for
        sum += g + h
    }
    sum += consume { (val i = x) -> i } //~ K27018 full-form-lambda
    sum += consume { [j, k] -> j + k } //~ K27018 bracket-form-lambda
    return sum
}
