package forms

fun a() = b()
     // ^^^^^ K10001 mutual-recursion
fun b() = a()
     // ^^^^^ K10001 mutual-recursion
open class Helper {
    fun s() = a()
           // ^^^ K10001 call-into-cycle
}
open class Base {
    companion object {
        fun inherited() = 1
    }
}
class C : Base() {
    fun d() = a()
           // ^^^ K10001 call-into-cycle
    fun ok() = 1
    fun p() = ok()
    fun methods() { d(); p() }
                 // ^^^ K10001 call-into-cycle
    companion object : Helper()
    fun companions() { println(s()) }
                            // ^^^ K10001 call-into-cycle
}
fun packaged() { forms.a() }
              // ^^^^^^^^^ K10001 call-into-cycle
            // ^ K10001 call-into-cycle
fun locals(): Int {
    fun first() = a()
               // ^^^ K10001 call-into-cycle
    fun second() = first()
                // ^^^^^^^ K10001 call-into-cycle
    println(second())
         // ^^^^^^^^ K10001 call-into-cycle
    return 1
}
fun blocks(flag: Boolean) {
    if (flag) {
           // ^ K10001 call-into-cycle
        a()
     // ^^^ K10001 call-into-cycle
    }
    val x = if (flag) { a() } else { 1 }
                     // ^^^ K10001 call-into-cycle
                   // ^ K10001 call-into-cycle
}
fun loops(flag: Boolean) {
    do {
    // ^ K10001 call-into-cycle
        a()
     // ^^^ K10001 call-into-cycle
    } while (flag)
    { a() }
   // ^^^ K10001 call-into-cycle
    println(1)
}
fun lambdas() {
    listOf(1).forEach { a() }
                     // ^^^ K10001 call-into-cycle
    println(1)
}
fun acyclic() {
    fun one() = 1
    one()
}
