// Local functions of one scope overload each other, and an inner function
// hides an outer one of the same name.
fun locals() {
    fun over(i: Int): Int = i
    fun over(s: String): String = s
    val a: Int = over(1)
    val b: String = over("")
    val c: String = over(1)
                 // ^^^^^^^ K08001 initializer-type
    if (a > 0) {
        fun over(i: Int): String = b
        val d: String = over(1)
        val e: Int = over(1)
                  // ^^^^^^^ K08001 initializer-type
    }
}
// An argument belongs to the parameter it names.
fun named() {
    fun f(a: Int, b: String): Int = 1
    fun f(a: String, b: Int): String = ""
    val x: Int = f(b = "x", a = 1)
    val y: String = f(b = 1, a = "")
    val z: String = f(b = "x", a = 1)
                 // ^^^^^^^^^^^^^^^^^ K08001 initializer-type
}
// On an implicit receiver kotlinc prefers the value to the function.
fun implicitReceivers() {
    val length: String.() -> Int = { 1 }
    fun String.length(): String = ""
    with("2") {
        val a: Int = length()
    }
}
