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
