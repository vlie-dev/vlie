open class Base(val n: Int)

class D : Base(1) {
       // ^^^^^^^ K24004
    constructor() : super(2)
}
