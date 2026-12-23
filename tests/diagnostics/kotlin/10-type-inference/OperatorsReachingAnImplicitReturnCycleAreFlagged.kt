// An operator is a call of its function, so kotlinc reports it at the
// operator, and at the brace of a block whose value the operator is. An `in`
// or `!in` condition of a `when` is one too. Kotlinc also rejects `contains`,
// which has to return `Boolean`.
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
    operator fun contains(o: V) = a()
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
class E
operator fun E.invoke() = a()
                       // ^^^ K10001 call-into-cycle
class H(val e: E)
object Single {
    operator fun invoke() = a()
                         // ^^^ K10001 call-into-cycle
}
object Extended
operator fun Extended.invoke() = a()
                              // ^^^ K10001 call-into-cycle
class C(val s: String) {
    companion object {
        operator fun invoke(i: Int) = a()
                                   // ^^^ K10001 call-into-cycle
    }
}
operator fun Int.times(o: V) = a()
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
fun invokedElsewhere(e: E, h: H) {
    println(e())
         // ^^^ K10001 convention-into-cycle
    println(h.e())
         // ^^^^^ K10001 convention-into-cycle
    println(Single())
         // ^^^^^^^^ K10001 convention-into-cycle
    println(Extended())
         // ^^^^^^^^^^ K10001 convention-into-cycle
    println(C(1))
         // ^^^^ K10001 convention-into-cycle
    println(C(""))
}
fun contained(x: V) {
    println(x in x)
         // ^^^^^^ K10001 convention-into-cycle
    println(x !in x)
         // ^^^^^^^ K10001 convention-into-cycle
    when (x) {
        in x -> println(1)
     // ^^^^ K10001 convention-into-cycle
        !in x -> println(2)
     // ^^^^^ K10001 convention-into-cycle
    }
    when {
        x in x -> println(3)
     // ^^^^^^ K10001 convention-into-cycle
    }
}
fun builtInOperand(x: V) {
    println(2 * x)
         // ^^^^^ K10001 convention-into-cycle
}
fun compound(x: V) {
    println("${x + x}")
            // ^^^^^ K10001 convention-into-cycle
    x[0]
 // ^^^^ K10001 convention-into-cycle
    println(1)
}
