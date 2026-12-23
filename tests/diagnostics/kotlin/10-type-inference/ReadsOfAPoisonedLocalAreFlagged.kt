// A local without a declared type takes the type of its initializer, so each
// read of one that holds a poisoned value reports too. A declared type stops
// it, and so does an initializer that only contains the poisoned call. A
// `when` reads its subject at each condition. The brace of a block reports its
// value's type, which a smart cast replaces.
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
fun smartCasts() {
    val x = a()
         // ^^^ K10001 call-into-cycle
    if (x is String) { x }
     // ^ K10001 poisoned-local-read
                    // ^ K10001 poisoned-local-read
    if (x !is String) { x }
     // ^ K10001 poisoned-local-read
                   // ^ K10001 poisoned-local-read
                     // ^ K10001 poisoned-local-read
    if (x != null) { x } else { x }
     // ^ K10001 poisoned-local-read
                  // ^ K10001 poisoned-local-read
                             // ^ K10001 poisoned-local-read
    if (x == 1) { x }
     // ^ K10001 poisoned-local-read
               // ^ K10001 poisoned-local-read
    if (x is Any) { val y = x; y }
     // ^ K10001 poisoned-local-read
                         // ^ K10001 poisoned-local-read
                            // ^ K10001 poisoned-local-read
    while (x is String) { x }
        // ^ K10001 poisoned-local-read
                       // ^ K10001 poisoned-local-read
}
fun smartCastInBranches() {
    val x = a()
         // ^^^ K10001 call-into-cycle
    when (x) {
       // ^ K10001 poisoned-local-read
        null -> { x }
     // ^^^^ K10001 poisoned-local-read
               // ^ K10001 poisoned-local-read
        2 -> x
     // ^ K10001 poisoned-local-read
          // ^ K10001 poisoned-local-read
        is String -> { x }
     // ^^^^^^^^^ K10001 poisoned-local-read
                    // ^ K10001 poisoned-local-read
        is Int, is Long -> { x }
     // ^^^^^^ K10001 poisoned-local-read
             // ^^^^^^^ K10001 poisoned-local-read
                          // ^ K10001 poisoned-local-read
        else -> { x }
               // ^ K10001 poisoned-local-read
    }
    when (x) {
       // ^ K10001 poisoned-local-read
        is String -> 1
     // ^^^^^^^^^ K10001 poisoned-local-read
        !is Long -> { x }
     // ^^^^^^^^ K10001 poisoned-local-read
                 // ^ K10001 poisoned-local-read
                   // ^ K10001 poisoned-local-read
        else -> { x }
               // ^ K10001 poisoned-local-read
    }
    when {
        x is String -> { x }
     // ^ K10001 poisoned-local-read
                      // ^ K10001 poisoned-local-read
        else -> { x }
             // ^ K10001 poisoned-local-read
               // ^ K10001 poisoned-local-read
    }
    when (val y = a()) {
               // ^^^ K10001 call-into-cycle
        is String -> { y }
     // ^^^^^^^^^ K10001 poisoned-local-read
                    // ^ K10001 poisoned-local-read
        else -> { y }
             // ^ K10001 poisoned-local-read
               // ^ K10001 poisoned-local-read
    }
}
