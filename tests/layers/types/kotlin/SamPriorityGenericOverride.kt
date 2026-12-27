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
fun numberCall(numbers: NumericActions) = numbers.submit(1) { "value" }
fun textCall(strings: TextActions) = strings.submit("input") { "value" }
