//! verdict: kotlinc 2.4.20 reject h=7d137c4c1a80353e INITIALIZER_TYPE_MISMATCH@39:25 INITIALIZER_TYPE_MISMATCH@41:19 INITIALIZER_TYPE_MISMATCH@43:22 INITIALIZER_TYPE_MISMATCH@46:19
//! tests: K10003 callable-references-have-their-functions-type
// `::f` has the function type of the function it names, which the expected
// type selects when the name is overloaded.
class R {
    fun omitted() = 1
    val property = 1
    fun over(i: Int) = i
    fun over(s: String) = s
}
fun length(s: String): Int = s.length
fun omitted(i: Int) = i
fun over(i: Int) = i
fun over(s: String) = s
fun String.extension() = 1
suspend fun suspending(): Int = 1
val property = 1
fun references(r: R) {
    val a: (String) -> Int = ::length
    val b: (Int) -> Int = ::omitted
    val c: (String) -> String = ::over
    val d: () -> Int = ::property
    val e: () -> R = ::R
    val f: () -> Int = r::omitted
    val g: (R) -> Int = R::omitted
    val h: (String) -> String = r::over
    val i: (R, Int) -> Int = R::over
    val j: () -> Int = r::property
    val k: (String) -> Int = String::extension
    val m: suspend () -> Int = ::suspending
    val n: suspend (String) -> Int = ::length
    val o: String.(Int) -> Char = String::get
    val p: (String, Int) -> Char = String::get
    val l = ::length
    println(l.name)
    listOf(1).map(::omitted)
}
fun mismatches() {
    val a: (Int) -> Int = ::length
                       // ^^^^^^^^ K08001 initializer-type
    val b: String = ::length
                 // ^^^^^^^^ K08001 initializer-type
    val e: () -> Int = ::suspending
                    // ^^^^^^^^^^^^ K08001 initializer-type
    val c = ::omitted
    val d: String = c(1)
                 // ^^^^ K08001 initializer-type
}
