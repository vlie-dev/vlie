//! verdict: kotlinc 2.5.0 reject h=49d4a9db366ccac2 NO_VALUE_FOR_PARAMETER@23:38 NO_VALUE_FOR_PARAMETER@23:38 NO_VALUE_FOR_PARAMETER@23:38
//! tests: K11002 reflective-vararg-invocation-on-smart-cast-receiver
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

import java.lang.reflect.Method
import java.lang.reflect.Constructor

sealed class Executable<T : Any> {
    class Ctor(val defaultsExecutable: Constructor<*>) : Executable<Constructor<*>>()
    class Fn(val defaultsExecutable: Method, val boxImpl: Method) : Executable<Method>()
    @Suppress("UNCHECKED_CAST")
    fun <T> newInstance(arguments: Array<Any?>): T {
        return when (this) {
            is Ctor -> defaultsExecutable.newInstance(*arguments)
            is Fn -> {
                val instance = defaultsExecutable.invoke(null, *arguments)
                boxImpl.invoke(null, instance)
            }
        } as T
    }
}
fun invalid(method: Method) { method.invoke() } //~ K11002
