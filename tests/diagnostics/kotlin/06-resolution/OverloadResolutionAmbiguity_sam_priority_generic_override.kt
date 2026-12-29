//! tests: K06008 sam-priority-generic-override
//! verdict: kotlinc 2.4.20 accept h=0761df2b0971c884
//! expect: none
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// ===== file: GenericActions.java =====
import java.util.function.Supplier;
public interface GenericActions<T> {
    int submit(T value, Supplier<String> action);
}
// ===== file: Use.kt =====
import java.util.function.Supplier
class NumericActions : GenericActions<Int> {
    override fun submit(value: Int, action: Supplier<String>): Int = value
    fun <T> submit(value: Int, action: () -> T): T = action()
}
class TextActions : GenericActions<String> {
    override fun submit(value: String, action: Supplier<String>): Int = value.length
    fun <T> submit(value: String, action: () -> T): T = action()
}
fun test(numbers: NumericActions, strings: TextActions) {
    val numberResult: Int = numbers.submit(1) { "value" }
    val stringResult: Int = strings.submit("input") { "value" }
}
