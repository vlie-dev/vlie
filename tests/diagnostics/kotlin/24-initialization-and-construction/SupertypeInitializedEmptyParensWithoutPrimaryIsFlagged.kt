open class Base

class E : Base() {
       // ^^^^^^ K24004
    constructor(x: Int)
}
