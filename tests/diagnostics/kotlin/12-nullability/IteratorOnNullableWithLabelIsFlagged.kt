fun f(xs: IntBox?) {
    loop@ for (x in xs) {
                 // ^^ K12009
        break@loop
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
