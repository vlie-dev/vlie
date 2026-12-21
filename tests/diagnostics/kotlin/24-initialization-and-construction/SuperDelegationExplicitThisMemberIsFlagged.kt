open class Base(val n: Int)

class D : Base {
    val m = 5
    constructor() : super(this.m)
                            // ^ K24005
}
