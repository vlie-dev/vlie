fun f(xs: IntBox?) {
    var ys: IntBox? = xs
    for (y in ys) {
           // ^^ K12009
    }
}

class IntBox(private val value: Int) {
    private var done = false
    operator fun iterator(): IntBox = this
    operator fun hasNext(): Boolean = !done
    operator fun next(): Int {
        done = true
        return value
    }
}
