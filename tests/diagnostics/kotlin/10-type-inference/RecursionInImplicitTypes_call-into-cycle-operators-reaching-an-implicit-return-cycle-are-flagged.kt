//! verdict: kotlinc 2.4.20 reject h=24c1b10e50b6c75d TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@11:31 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@13:32 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@15:30 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@17:30 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@19:33 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@21:32 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@23:26 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@25:32 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@27:29 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@29:34 INAPPLICABLE_OPERATOR_MODIFIER@31:5 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@31:35 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@35:31 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@37:35 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@40:30 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@43:27 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@47:29 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@51:34 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@55:39 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@59:32 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@61:11 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@63:11 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@65:14 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@65:16 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@68:15 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@68:17 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@72:13 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@74:13 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@76:13 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@78:13 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@80:13 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@84:13 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@86:13 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@88:13 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@92:13 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@94:13 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@98:13 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@100:13 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@102:13 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@104:13 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@106:13 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@111:13 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@113:13 UNRESOLVED_REFERENCE@113:15 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@116:9 UNRESOLVED_REFERENCE@118:9 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@118:9 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@122:9 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@127:13 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@131:16 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@133:5
//! tests: K10001 call-into-cycle
//! tests: K10001 convention-into-cycle
//! tests: K10001 member-self-recursion
//! tests: K10001 mutual-recursion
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
