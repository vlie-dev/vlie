//! tests: K12004 when-condition-write
//! verdict: kotlinc 2.5.0 reject h=18c9097660897839 COMMA_IN_WHEN_CONDITION_WITHOUT_ARGUMENT@8:18 UNSAFE_CALL@9:18
class S(val length: Int)
inline fun <R> run(block: () -> R): R = block()
fun test(p: S?) {
    var x = p
    when {
        x == null, run { x = null; false } -> {} //~ K22007 comma-without-subject
        else -> x.length //~ K12004 when-condition-write
    }
}
