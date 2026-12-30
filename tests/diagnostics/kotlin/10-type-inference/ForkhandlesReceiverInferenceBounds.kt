//! verdict: kotlinc 2.5.0 accept h=675d7f97dfdb8a83
//! language-version: 2.4
//! tests: K10004 forkhandles-bounds
//! expect: none
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

abstract class Container<DATA>(private val data: DATA) {
    fun unwrap() = data
    protected fun <OUT, IN> requiredList(
        read: (IN) -> OUT, write: (OUT) -> IN?, vararg metadata: String
    ): List<OUT> = TODO()
    protected fun <IN, OUT> requiredList(read: (IN) -> OUT, vararg metadata: String) =
        requiredList(read, { error("missing") }, *metadata)
    @JvmName("containerRequiredList")
    protected fun <OUT : Container<DATA>?> requiredList(read: (DATA) -> OUT, vararg metadata: String) =
        requiredList(read, { it?.unwrap() }, *metadata)
    protected fun <OUT, IN> optionalList(
        read: (IN) -> OUT, write: (OUT) -> IN?, vararg metadata: String
    ): List<OUT>? = TODO()
    protected fun <OUT, IN> optionalList(read: (IN) -> OUT, vararg metadata: String) =
        optionalList(read, { error("missing") }, *metadata)
    @JvmName("containerOptionalList")
    protected fun <OUT : Container<DATA>?> optionalList(read: (DATA) -> OUT, vararg metadata: String) =
        optionalList(read, { it?.unwrap() }, *metadata)
}
