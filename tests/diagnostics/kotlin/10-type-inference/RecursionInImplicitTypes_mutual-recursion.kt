//! verdict: kotlinc 2.4.20 reject h=7057e5a4c1ed168d INAPPLICABLE_OPERATOR_MODIFIER@10:5 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@10:36 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@12:26 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@14:31 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@16:22 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@18:33 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@20:19 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@22:68 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@24:55 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@26:40 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@28:29 HAS_NEXT_MISSING@37:15 NEXT_MISSING@37:15
//! tests: K10001 mutual-recursion
// Kotlinc reports nothing at a comparison, an equality, an iteration, a
// destructuring declaration or a delegated local, even when the operator's
// function is on a cycle: only the declarations report. It also rejects
// `compareTo` and `equals`, whose return types are fixed, and the loop, whose
// iterator has no `hasNext`.
import kotlin.reflect.KProperty
class V {
    operator fun compareTo(o: V) = compared(o)
                              // ^^^^^^^^^^^^^ K10001 mutual-recursion
    fun compared(o: V) = compareTo(o)
                    // ^^^^^^^^^^^^^^ K10001 mutual-recursion
    operator fun iterator() = iterated()
                         // ^^^^^^^^^^^^ K10001 mutual-recursion
    fun iterated() = iterator()
                // ^^^^^^^^^^^^ K10001 mutual-recursion
    operator fun component1() = first()
                           // ^^^^^^^^^ K10001 mutual-recursion
    fun first() = component1()
             // ^^^^^^^^^^^^^^ K10001 mutual-recursion
    operator fun getValue(thisRef: Any?, property: KProperty<*>) = read(thisRef, property)
                                                              // ^^^^^^^^^^^^^^^^^^^^^^^^^ K10001 mutual-recursion
    fun read(thisRef: Any?, property: KProperty<*>) = getValue(thisRef, property)
                                                 // ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^ K10001 mutual-recursion
    override fun equals(other: Any?) = same(other)
                                  // ^^^^^^^^^^^^^ K10001 mutual-recursion
    fun same(other: Any?) = equals(other)
                       // ^^^^^^^^^^^^^^^ K10001 mutual-recursion
}
fun comparison(x: V, y: V) {
    println(x < y)
    println(x >= y)
    println(x == y)
}
fun iteration(x: V) {
    for (e in x) {
        println(1)
    }
}
fun destructuring(x: V) {
    val (first) = x
}
fun delegation(x: V) {
    val delegated by x
}
