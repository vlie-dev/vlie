typealias Done = Unit
typealias ChainedDone = Done
typealias MaybeDone = Unit?
typealias Res = Unit

class Scoped {
    class Res

    fun shadowed(): Res {
    } //~ K20001
}

fun fallsThrough(): Done {
}

fun chained(): ChainedDone {
}

fun nullableAlias(): MaybeDone {
} //~ K20001
