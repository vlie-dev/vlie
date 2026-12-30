//! tests: K20001 unit-typealias
typealias Done = Unit
typealias ChainedDone = Done
typealias MaybeDone = Unit?
typealias Res = Unit

class Scoped {
    class Res

    fun shadowed(): Res {
    } //~ K20001 shadowed-alias
}

fun fallsThrough(): Done {
}

fun chained(): ChainedDone {
}

fun nullableAlias(): MaybeDone {
} //~ K20001 nullable-unit-alias
