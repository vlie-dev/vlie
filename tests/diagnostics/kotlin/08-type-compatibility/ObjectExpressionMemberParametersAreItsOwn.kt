// An object expression's member reads its own parameters, and the enclosing
// function's only where it declares none of that name.
fun top(input: String) {
    val o = object {
        fun z(input: Int) { val y: String = input }
                                         // ^^^^^ K08001 own-parameter-shadows-enclosing
        fun w() { val y: String = input }
    }
}
