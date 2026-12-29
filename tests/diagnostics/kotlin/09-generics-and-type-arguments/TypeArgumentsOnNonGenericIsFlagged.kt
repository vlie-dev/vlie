//! verdict: kotlinc 2.4.20 reject h=6103d35711c860cf WRONG_NUMBER_OF_TYPE_ARGUMENTS@3:15 TYPE_ARGUMENTS_NOT_ALLOWED@5:13
class C<T> {
    val x: Int<String> = 0
           // ^^^^^^^^ K09002
    val y: T<String>? = null
//          ^^^^^^^^ K09003
}
