//! verdict: kotlinc 2.4.20 reject h=1cf5baba4811eba1 TYPE_PARAMETER_IS_NOT_AN_EXPRESSION@5:9
//! tests: K09016 class-type-parameter-used-in-method-body
class Box<T> {
    fun use() {
        T
     // ^ K09016
    }
}
