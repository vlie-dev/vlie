//! verdict: kotlinc 2.4.20 reject h=3f47e38d1ead4d88 CANNOT_INFER_PARAMETER_TYPE@17:12 ARGUMENT_TYPE_MISMATCH@17:25
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
package extbound

class Mapper {
    fun toJsonString(obj: Any, type: java.lang.reflect.Type): String = ""
}

inline fun <reified T : Any> Mapper.toJsonString(obj: T): String =
    toJsonString(obj, T::class.java)

fun Any?.serialize(mapper: Mapper): String =
    if (this == null) "" else mapper.toJsonString(this)

fun Any?.serializeUnguarded(mapper: Mapper): String =
    mapper.toJsonString(this) //~ K10005
