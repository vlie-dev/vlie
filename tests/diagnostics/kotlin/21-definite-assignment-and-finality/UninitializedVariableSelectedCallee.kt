//! verdict: kotlinc 2.5.0 reject h=9841bb25809ee34b UNINITIALIZED_PARAMETER@21:32 UNINITIALIZED_VARIABLE@24:12 UNINITIALIZED_VARIABLE@28:15
//! tests: K21001 default-call-selected-factory
//! tests: K21001 definite-assignment-function-value-call
//! tests: K21001 definite-assignment-written-receiver-function-value-call
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

class Model
fun model(): Model = Model()
fun screen(model: Model = model()): Model = model
fun withLater(value: Model = model(), model: Model = Model()): Model = value
fun localFactory(): Int {
    fun count(): Int = 1
    fun use(count: Int = count()): Int = count
    return use()
}
class Builder {
    fun defaultModel(): Model = Model()
    fun build(defaultModel: Model = defaultModel()): Model = defaultModel
}
fun laterCallable(value: Int = callback(), callback: () -> Int = { 1 }): Int = value //~ K21001
fun unassignedCallable(): Int {
    val callback: () -> Int
    return callback() //~ K21001
}
fun unassignedReceiverCallable(): Int {
    val callback: String.() -> Int
    return "".callback() //~ K21001
}
