import kotlin.math.abs

val offset: Int = 3
fun distance(value: Int): Int = abs(value - offset)

class Point(val x: Int) {
    companion object {
        val origin = Point(0)
    }
}

println(distance(Point.origin.x))
