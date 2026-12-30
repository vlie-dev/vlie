//! verdict: kotlinc 2.4.20 reject h=dbc1de40558d9479 INITIALIZER_TYPE_MISMATCH@26:29 INITIALIZER_TYPE_MISMATCH@28:22 INITIALIZER_TYPE_MISMATCH@30:25 INITIALIZER_TYPE_MISMATCH@33:26 INITIALIZER_TYPE_MISMATCH@35:37 INITIALIZER_TYPE_MISMATCH@37:26 INITIALIZER_TYPE_MISMATCH@43:31
//! tests: K10003 callable-references-adapt-to-the-expected-type
// A reference to a function adapts to the function type the context expects:
// it leaves out parameters with a default value and drops the result where
// `Unit` is expected. A function value doesn't.
class R {
    fun member(i: Int = 1) = i
    fun over(i: Int, j: Int = 1) = i
    fun over(s: String) = s
}
fun options(s: String = ""): String = s
fun three(a: Int, b: Int = 1, c: Int = 2): Int = a
fun adapted(r: R) {
    val a: () -> String = ::options
    val b: (Int) -> Int = ::three
    val c: (Int, Int) -> Unit = ::three
    val d: () -> Int = r::member
    val e: () -> Unit = r::member
    val f: (R) -> Unit = R::member
    val g: (Int) -> Unit = r::over
    fun local(i: Int = 1): Int = i
    val h: () -> Unit = ::local
    listOf(1).forEach(::three)
}
fun mismatches(r: R) {
    val a: (String) -> Unit = ::three
                           // ^^^^^^^ K08001 initializer-type
    val b: () -> Int = ::three
                    // ^^^^^^^ K08001 initializer-type
    val c: () -> String = r::member
                       // ^^^^^^^^^ K08001 initializer-type
    val value = { i: Int -> i }
    val d: (Int) -> Unit = value
                        // ^^^^^ K08001 initializer-type
    val e: suspend (String) -> Unit = ::three
                                   // ^^^^^^^ K08001 initializer-type
    val f: (R) -> String = R::member
                        // ^^^^^^^^^ K08001 initializer-type
}
fun spread(vararg values: Int): Int = values.size
fun varargAdaptation() {
    val ok: (Int, Int) -> Unit = ::spread
    val bad: (String) -> Unit = ::spread
                             // ^^^^^^^^ K08001 initializer-type
}
