open class Base(val n: Int)

class D : Base {
    constructor() : super(value())
                       // ^^^^^ K24005

    fun value(): Int = 1
}
