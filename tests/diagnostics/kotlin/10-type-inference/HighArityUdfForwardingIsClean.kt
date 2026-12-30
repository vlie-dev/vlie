//! expect: none
//! verdict: kotlinc 2.4.20 accept h=bdbfb913f629ac87
// Regression for high-arity generic UDF forwarding (arity 16..22): simultaneous
// equality substitution in the constraint solver settles in O(K) steps instead
// of hitting the incorporation step cap (K90001).
import kotlin.reflect.KFunction16
import kotlin.reflect.KFunction22
import kotlin.reflect.KProperty0

interface NamedUdf<R, Self>
class Named16<T1, T2, T3, T4, T5, T6, T7, T8, T9, T10, T11, T12, T13, T14, T15, T16, R> :
    NamedUdf<R, Named16<T1, T2, T3, T4, T5, T6, T7, T8, T9, T10, T11, T12, T13, T14, T15, T16, R>>
class Named22<
    T1, T2, T3, T4, T5, T6, T7, T8, T9, T10, T11,
    T12, T13, T14, T15, T16, T17, T18, T19, T20, T21, T22, R,
> : NamedUdf<
    R,
    Named22<T1, T2, T3, T4, T5, T6, T7, T8, T9, T10, T11, T12, T13, T14, T15, T16, T17, T18, T19, T20, T21, T22, R>,
>

fun interface Udf16<T1, T2, T3, T4, T5, T6, T7, T8, T9, T10, T11, T12, T13, T14, T15, T16, R> {
    fun call(
        t1: T1, t2: T2, t3: T3, t4: T4, t5: T5, t6: T6, t7: T7, t8: T8,
        t9: T9, t10: T10, t11: T11, t12: T12, t13: T13, t14: T14, t15: T15, t16: T16,
    ): R
}

fun interface Udf22<
    T1, T2, T3, T4, T5, T6, T7, T8, T9, T10, T11,
    T12, T13, T14, T15, T16, T17, T18, T19, T20, T21, T22, R,
> {
    fun call(
        t1: T1, t2: T2, t3: T3, t4: T4, t5: T5, t6: T6, t7: T7, t8: T8, t9: T9, t10: T10, t11: T11,
        t12: T12, t13: T13, t14: T14, t15: T15, t16: T16, t17: T17, t18: T18, t19: T19, t20: T20, t21: T21, t22: T22,
    ): R
}

class UdfReg

inline fun <R, reified U : NamedUdf<R, *>> UdfReg.register(value: U): U = value

inline fun <
    reified T1, reified T2, reified T3, reified T4, reified T5, reified T6, reified T7, reified T8,
    reified T9, reified T10, reified T11, reified T12, reified T13, reified T14, reified T15, reified T16,
    reified R,
> udf(
    name: String,
    nondet: Boolean,
    func: Udf16<T1, T2, T3, T4, T5, T6, T7, T8, T9, T10, T11, T12, T13, T14, T15, T16, R>,
): Named16<T1, T2, T3, T4, T5, T6, T7, T8, T9, T10, T11, T12, T13, T14, T15, T16, R> = Named16()

inline fun <
    reified T1, reified T2, reified T3, reified T4, reified T5, reified T6, reified T7, reified T8,
    reified T9, reified T10, reified T11, reified T12, reified T13, reified T14, reified T15, reified T16,
    reified R,
> UdfReg.register(
    func: KProperty0<(T1, T2, T3, T4, T5, T6, T7, T8, T9, T10, T11, T12, T13, T14, T15, T16) -> R>,
    nondet: Boolean = false,
): Named16<T1, T2, T3, T4, T5, T6, T7, T8, T9, T10, T11, T12, T13, T14, T15, T16, R> =
    register(udf(func.name, nondet, func.get()))

inline fun <
    reified T1, reified T2, reified T3, reified T4, reified T5, reified T6, reified T7, reified T8,
    reified T9, reified T10, reified T11, reified T12, reified T13, reified T14, reified T15, reified T16,
    reified R,
> UdfReg.register(
    func: KFunction16<T1, T2, T3, T4, T5, T6, T7, T8, T9, T10, T11, T12, T13, T14, T15, T16, R>,
    nondet: Boolean = false,
): Named16<T1, T2, T3, T4, T5, T6, T7, T8, T9, T10, T11, T12, T13, T14, T15, T16, R> =
    register(udf(func.name, nondet, func))

inline fun <
    reified T1, reified T2, reified T3, reified T4, reified T5, reified T6, reified T7, reified T8,
    reified T9, reified T10, reified T11, reified T12, reified T13, reified T14, reified T15, reified T16,
    reified T17, reified T18, reified T19, reified T20, reified T21, reified T22, reified R,
> udf(
    name: String,
    nondet: Boolean,
    func: Udf22<T1, T2, T3, T4, T5, T6, T7, T8, T9, T10, T11, T12, T13, T14, T15, T16, T17, T18, T19, T20, T21, T22, R>,
): Named22<T1, T2, T3, T4, T5, T6, T7, T8, T9, T10, T11, T12, T13, T14, T15, T16, T17, T18, T19, T20, T21, T22, R> =
    Named22()

inline fun <
    reified T1, reified T2, reified T3, reified T4, reified T5, reified T6, reified T7, reified T8,
    reified T9, reified T10, reified T11, reified T12, reified T13, reified T14, reified T15, reified T16,
    reified T17, reified T18, reified T19, reified T20, reified T21, reified T22, reified R,
> UdfReg.register(
    func: KProperty0<(T1, T2, T3, T4, T5, T6, T7, T8, T9, T10, T11, T12, T13, T14, T15, T16, T17, T18, T19, T20, T21, T22) -> R>,
    nondet: Boolean = false,
): Named22<T1, T2, T3, T4, T5, T6, T7, T8, T9, T10, T11, T12, T13, T14, T15, T16, T17, T18, T19, T20, T21, T22, R> =
    register(udf(func.name, nondet, func.get()))

inline fun <
    reified T1, reified T2, reified T3, reified T4, reified T5, reified T6, reified T7, reified T8,
    reified T9, reified T10, reified T11, reified T12, reified T13, reified T14, reified T15, reified T16,
    reified T17, reified T18, reified T19, reified T20, reified T21, reified T22, reified R,
> UdfReg.register(
    func: KFunction22<T1, T2, T3, T4, T5, T6, T7, T8, T9, T10, T11, T12, T13, T14, T15, T16, T17, T18, T19, T20, T21, T22, R>,
    nondet: Boolean = false,
): Named22<T1, T2, T3, T4, T5, T6, T7, T8, T9, T10, T11, T12, T13, T14, T15, T16, T17, T18, T19, T20, T21, T22, R> =
    register(udf(func.name, nondet, func))
