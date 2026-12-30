//! tests: K06011 extension-property-does-not-answer-nullable-call
//! verdict: kotlinc 2.4.20 reject h=2576cc96f97b949c UNSAFE_OPERATOR_CALL@19:30 UNSAFE_CALL@20:26 UNSAFE_INFIX_CALL@21:29 UNSAFE_CALL@22:25
class A {
    operator fun plus(n: Int): Int = n
    fun run2(n: Int): Int = n
    infix fun with2(n: Int): Int = n
}

class B {
    val n: Int = 1
}

val <T> T.plus: Int get() = 0
val <T> T.run2: Int get() = 0
val <T> T.with2: Int get() = 0
val <T> T.act: () -> Int get() = { 0 }
fun B?.n(): Int = 0

fun operator(a: A?): Int = a + 1 //~ K12005
fun named(a: A?): Int = a.run2(1) //~ K12004
fun infixed(a: A?): Int = a with2 1 //~ K12008
fun read(b: B?): Int = b.n //~ K12004
fun callable(a: A?): Int = a.act()
fun property(a: A?): Int = a.plus
