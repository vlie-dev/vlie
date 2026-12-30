//! tests: K06004 type-parameter-beside-function-of-its-name-is-no-value
//! verdict: kotlinc 2.4.20 reject h=659d9ed6d041c265 TYPE_PARAMETER_IS_NOT_AN_EXPRESSION@5:35
fun E() {}

inline fun <reified E> f(): Any = E
//                                ^ K09016
