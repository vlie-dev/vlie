//! tests: K10003 postponed-atom-object-argument-missing-member
//! verdict: kotlinc 2.4.20 reject h=d479d2c144a62647 CANNOT_INFER_PARAMETER_TYPE@6:31 TOO_MANY_ARGUMENTS@6:31 CANNOT_INFER_PARAMETER_TYPE@6:38 UNRESOLVED_REFERENCE@6:40
fun <T> nested(block: (T) -> Int): List<T> = emptyList()
open class Base
fun test() {
    val value = object : Base(nested { missingName() }) {}
    //~^ K06004
    //~^^ K10003
}
