//! verdict: kotlinc 2.4.20 reject h=ab80510f9e71286f INITIALIZER_TYPE_MISMATCH@17:19
//! tests: K10006 invoke-operator-types-its-lambda-arguments
// The call of a value of a class type is the call of its `invoke` operator,
// so a lambda argument takes its types from the operator's parameter.
class Later<T>
interface Callback<E> {
    operator fun <T> invoke(f: (E) -> T): Later<T>
}
class Runner {
    operator fun invoke(f: (Int) -> String): Int = f(1).length
}
fun calls(callback: Callback<String>, run: Runner) {
    val a: Later<Char> = callback { it[0] }
    val b = callback { it }
    val c = callback {}
    val d: Int = run { n -> n.toString() }
    val e: String = run { n -> n.toString() }
                 // ^^^^^^^^^^^^^^^^^^^^^^^^^ K08001 initializer-type
    b.let { later -> run { n -> later.toString() + n } }
}
