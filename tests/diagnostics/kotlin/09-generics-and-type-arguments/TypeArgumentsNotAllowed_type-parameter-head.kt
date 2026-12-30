//! verdict: kotlinc 2.4.20 reject h=6103d35711c860cf WRONG_NUMBER_OF_TYPE_ARGUMENTS@7:15 TYPE_ARGUMENTS_NOT_ALLOWED@9:13
//! tests: K09002 binary-nongeneric-type
//! tests: K09003 binary-nongeneric-type
//! tests: K09003 type-parameter-head
//! tests: K09003 recovery
class C<T> {
    val x: Int<String> = 0
           // ^^^^^^^^ K09002
    val y: T<String>? = null
//          ^^^^^^^^ K09003
}
