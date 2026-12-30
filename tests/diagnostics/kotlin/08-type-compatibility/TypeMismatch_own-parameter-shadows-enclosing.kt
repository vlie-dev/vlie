//! verdict: kotlinc 2.4.20 reject h=a0d7c394d72092b4 INITIALIZER_TYPE_MISMATCH@6:43
// An object expression's member reads its own parameters, and the enclosing
// function's only where it declares none of that name.
fun top(input: String) {
    val o = object {
        fun z(input: Int) { val y: String = input }
                                         // ^^^^^ K08001 own-parameter-shadows-enclosing
        fun w() { val y: String = input }
    }
}
