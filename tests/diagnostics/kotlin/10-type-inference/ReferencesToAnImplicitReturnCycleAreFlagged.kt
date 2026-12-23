// A callable reference has its function's return type in its own type, so
// kotlinc reports the reference, and a call of the function value it gives.
class V {
    fun mem() = a()
             // ^^^ K10001 call-into-cycle
}
fun a() = b()
     // ^^^^^ K10001 mutual-recursion
fun b() = a()
     // ^^^^^ K10001 mutual-recursion
fun poisoned() = a()
              // ^^^ K10001 call-into-cycle
fun over(i: Int) = a()
                // ^^^ K10001 call-into-cycle
fun over(s: String) = 1
fun referencesItself() = ::referencesItself
                    // ^^^^^^^^^^^^^^^^^^^^ K10001 self-recursion
fun throughReference() = ::callsBack
                    // ^^^^^^^^^^^^^ K10001 mutual-recursion
fun callsBack() = throughReference()
             // ^^^^^^^^^^^^^^^^^^^^ K10001 mutual-recursion
fun reference() {
    println(::poisoned)
         // ^^^^^^^^^^ K10001 reference-into-cycle
}
fun members(v: V) {
    println(v::mem)
         // ^^^^^^ K10001 reference-into-cycle
    println(V::mem)
         // ^^^^^^ K10001 reference-into-cycle
}
fun selected() {
    val f: (Int) -> Any = ::over
                       // ^^^^^^ K10001 reference-into-cycle
    val g: (String) -> Any = ::over
    println(f)
    println(g)
}
fun local() {
    fun inner() = a()
               // ^^^ K10001 call-into-cycle
    println(::inner)
         // ^^^^^^^ K10001 reference-into-cycle
}
fun called(v: V) {
    val k = ::poisoned
         // ^^^^^^^^^^ K10001 reference-into-cycle
    k()
 // ^^^ K10001 reference-into-cycle
    val m = v::mem
         // ^^^^^^ K10001 reference-into-cycle
    m()
 // ^^^ K10001 reference-into-cycle
    val j = k
         // ^ K10001 reference-into-cycle
    j.invoke()
 // ^ K10001 reference-into-cycle
 // ^^^^^^^^^^ K10001 reference-into-cycle
    println(1)
}
