//! verdict: kotlinc 2.4.20 reject h=c0ba7e9691b23ae7 CYCLIC_GENERIC_UPPER_BOUND@5:6 CYCLIC_GENERIC_UPPER_BOUND@5:12 CANNOT_INFER_PARAMETER_TYPE@6:5 ARGUMENT_TYPE_MISMATCH@6:9
interface A<E>
fun <F> baz(a: A<F>) {}

fun <S, T, U> cyc(s: S) where S : T, S : U, U : S { //~ K09011
    baz(s) //~ K10004 cyclic-sibling-bounds-fork
}
