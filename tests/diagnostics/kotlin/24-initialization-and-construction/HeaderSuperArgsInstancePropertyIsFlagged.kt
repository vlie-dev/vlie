open class Base(val n: Int)

class D(val x: Int) : Base(other) {
                        // ^^^^^ K24005
    val other = 1
}
