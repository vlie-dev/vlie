//! verdict: kotlinc 2.5.0 reject h=5262c6ef4ac16064 NONE_APPLICABLE@19:24 NO_VALUE_FOR_PARAMETER@19:24
//! tests: K11002 java-arrays-nullable-object-element
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

import java.nio.ByteBuffer
import java.util.Arrays

open class Server(val kind: Int)
data class Row(val values: Array<ByteBuffer?>) : Server(1) {
    override fun equals(other: Any?): Boolean {
        if (this === other) return true
        if (javaClass != other?.javaClass) return false
        other as Row
        return Arrays.equals(values, other.values)
    }
    override fun hashCode(): Int = Arrays.hashCode(values)
}
fun invalid() = Arrays.hashCode() //~ K11002
