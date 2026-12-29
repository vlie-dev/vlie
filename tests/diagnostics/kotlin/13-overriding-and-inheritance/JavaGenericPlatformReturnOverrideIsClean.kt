//! expect: none
//! verdict: kotlinc 2.4.20 accept h=e2b98325e7bed1b5
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// ===== file: Reader.java =====
public interface Reader {
    <T> T read(Class<T> type);
}
// ===== file: Use.kt =====
class NullableReader : Reader {
    override fun <V> read(type: Class<V>): V? = null
}
