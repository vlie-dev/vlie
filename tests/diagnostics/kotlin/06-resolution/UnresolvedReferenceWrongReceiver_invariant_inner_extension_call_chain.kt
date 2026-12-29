//! tests: K06011 invariant-inner-extension-call-chain
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=357e7c9387cc7db9
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

import kotlin.reflect.KProperty1

interface Amount
class Employee(val salary: Amount)
class Validate<E>(val obj: E) {
    inner class Prop<T>(val property: KProperty1<E, T?>)
    @JvmName("validateValue")
    fun <T> validate(p: KProperty1<E, T?>): Prop<T?> = Prop(p)
    @JvmName("validateIterable")
    fun <T> validate(p: KProperty1<E, Iterable<T>?>): Prop<Iterable<T>?> = Prop(p)
    @JvmName("validateArray")
    fun <T> validate(p: KProperty1<E, Array<T>?>): Prop<Array<T>?> = Prop(p)
}
inline fun <E> validate(obj: E, block: Validate<E>.(E) -> Unit): E {
    Validate(obj).block(obj)
    return obj
}

@JvmName("doubleDigits")
fun <E> Validate<E>.Prop<Double?>.digits(max: Int = 0): Validate<E>.Prop<Double?> = this
@JvmName("decimalDigits")
fun <E> Validate<E>.Prop<java.math.BigDecimal?>.digits(max: Int = 0): Validate<E>.Prop<java.math.BigDecimal?> = this
@JvmName("floatDigits")
fun <E> Validate<E>.Prop<Float?>.digits(max: Int = 0): Validate<E>.Prop<Float?> = this
@JvmName("amountDigits")
fun <E, T : Amount> Validate<E>.Prop<T?>.digits(max: Int = 0): Validate<E>.Prop<T?> = this
fun <E, T : Amount> Validate<E>.Prop<T?>.currency(): Validate<E>.Prop<T?> = this

fun money(v: Employee) = validate(v) {
    val result: Validate<Employee>.Prop<Amount?> = validate(Employee::salary).digits(max = 2)
    result.currency()
    validate(Employee::salary).digits(max = 2).currency()
}
