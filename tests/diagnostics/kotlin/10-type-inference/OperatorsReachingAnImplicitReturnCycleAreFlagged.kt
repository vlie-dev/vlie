// An operator is a call of its function, so kotlinc reports it at the
// operator, and at the brace of a block whose value the operator is.
class V {
    operator fun plus(o: V) = a()
                           // ^^^ K10001 call-into-cycle
    operator fun minus(o: V) = a()
                            // ^^^ K10001 call-into-cycle
    operator fun div(o: V) = a()
                          // ^^^ K10001 call-into-cycle
    operator fun rem(o: V) = a()
                          // ^^^ K10001 call-into-cycle
    operator fun unaryMinus() = a()
                             // ^^^ K10001 call-into-cycle
    operator fun unaryPlus() = a()
                            // ^^^ K10001 call-into-cycle
    operator fun not() = a()
                      // ^^^ K10001 call-into-cycle
    operator fun get(i: Int) = a()
                            // ^^^ K10001 call-into-cycle
    operator fun invoke() = a()
                         // ^^^ K10001 call-into-cycle
    operator fun rangeTo(o: V) = a()
                              // ^^^ K10001 call-into-cycle
}
class S {
    operator fun plus(o: S) = this + o
                         // ^^^^^^^^^^ K10001 member-self-recursion
    operator fun invoke(i: Int) = b()
                               // ^^^ K10001 call-into-cycle
}
operator fun V.times(o: V) = a()
                          // ^^^ K10001 call-into-cycle
fun a() = b()
     // ^^^^^ K10001 mutual-recursion
fun b() = a()
     // ^^^^^ K10001 mutual-recursion
fun op(x: V) { x + x }
          // ^ K10001 convention-into-cycle
            // ^^^^^ K10001 convention-into-cycle
fun idx(x: V) { x[0] }
           // ^ K10001 convention-into-cycle
             // ^^^^ K10001 convention-into-cycle
fun arithmetic(x: V) {
    println(x - x)
         // ^^^^^ K10001 convention-into-cycle
    println(x * x)
         // ^^^^^ K10001 convention-into-cycle
    println(x / x)
         // ^^^^^ K10001 convention-into-cycle
    println(x % x)
         // ^^^^^ K10001 convention-into-cycle
    println(x..x)
         // ^^^^ K10001 convention-into-cycle
}
fun unary(x: V) {
    println(-x)
         // ^^ K10001 convention-into-cycle
    println(+x)
         // ^^ K10001 convention-into-cycle
    println(!x)
         // ^^ K10001 convention-into-cycle
}
fun invoked(x: V, s: S) {
    println(x())
         // ^^^ K10001 convention-into-cycle
    println(s(1))
         // ^^^^ K10001 convention-into-cycle
}
fun compound(x: V) {
    println("${x + x}")
            // ^^^^^ K10001 convention-into-cycle
    x[0]
 // ^^^^ K10001 convention-into-cycle
    println(1)
}
