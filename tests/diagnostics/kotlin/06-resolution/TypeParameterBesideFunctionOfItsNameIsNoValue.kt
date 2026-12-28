//! verdict: kotlinc 2.4.20 reject h=659d9ed6d041c265 TYPE_PARAMETER_IS_NOT_AN_EXPRESSION@4:35
fun E() {}

inline fun <reified E> f(): Any = E
//                                ^ K09016
