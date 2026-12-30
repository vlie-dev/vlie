//! verdict: kotlinc 2.4.20 accept h=da04c6186599fde6
//! tests: K06004 local-vararg-functions-read-an-array
//! expect: none
// The `vararg` parameter of a local function is an array in its body, and a
// call gives it any number of arguments.
fun use(): Int {
    fun count(vararg xs: Int): Int = xs.size
    fun join(sep: String, vararg xs: String): String = sep + xs.size
    fun many(vararg xs: Int, last: String = ""): Int = xs.size
    val a: Int = count(1, 2, 3)
    val b: Int = count()
    val c: String = join(",", "a", "b")
    val d: Int = count(*intArrayOf(1, 2))
    val e: Int = many(1, 2, last = "x")
    fun apply(vararg steps: (String) -> Int): Int = steps.size
    val f: Int = apply({ it.length }, { s -> s.length })
    val reference: (IntArray) -> Int = ::count
    return a + b + d + e + f + c.length + reference(intArrayOf())
}
