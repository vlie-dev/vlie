// A local without a declared type takes the type of its initializer, so each
// read of one that holds a poisoned value reports too. A declared type stops
// it, and so does an initializer that only contains the poisoned call.
class V {
    fun mem() = a()
             // ^^^ K10001 call-into-cycle
    operator fun plus(o: V) = a()
                           // ^^^ K10001 call-into-cycle
}
fun a() = b()
     // ^^^^^ K10001 mutual-recursion
fun b() = a()
     // ^^^^^ K10001 mutual-recursion
fun read() {
    val x = a()
         // ^^^ K10001 call-into-cycle
    println(x)
         // ^ K10001 poisoned-local-read
    val y = x
         // ^ K10001 poisoned-local-read
    println(y)
         // ^ K10001 poisoned-local-read
}
fun value() { val x = a(); x }
         // ^ K10001 poisoned-local-read
                   // ^^^ K10001 call-into-cycle
                        // ^ K10001 poisoned-local-read
fun operator(v: V) {
    val x = v + v
         // ^^^^^ K10001 convention-into-cycle
    println(x)
         // ^ K10001 poisoned-local-read
}
fun safe(v: V?) {
    val x = v?.mem()
         // ^^^^^^^^ K10001 call-into-cycle
    println(x)
         // ^ K10001 poisoned-local-read
}
fun assigned() {
    var x = a()
         // ^^^ K10001 call-into-cycle
    x = a()
 // ^ K10001 poisoned-local-read
     // ^^^ K10001 call-into-cycle
    println(x)
         // ^ K10001 poisoned-local-read
}
fun template() {
    val x = a()
         // ^^^ K10001 call-into-cycle
    println("$x ${x}")
           // ^ K10001 poisoned-local-read
               // ^ K10001 poisoned-local-read
}
fun lambda() {
    val f = { a() }
           // ^^^ K10001 call-into-cycle
    println(f)
         // ^ K10001 poisoned-local-read
    f()
 // ^^^ K10001 poisoned-local-read
    println(1)
}
fun functionExpression() {
    val f = fun() = a()
                 // ^^^ K10001 call-into-cycle
    println(f())
         // ^^^ K10001 poisoned-local-read
}
fun declared() {
    val x: Any = a()
              // ^^^ K10001 call-into-cycle
    println(x)
}
fun contained(flag: Boolean) {
    val x = if (flag) a() else 1
                   // ^^^ K10001 call-into-cycle
    println(x)
}
