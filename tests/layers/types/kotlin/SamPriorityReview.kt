// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// ===== file: Actions.java =====
import java.util.function.Supplier;
import kotlin.jvm.functions.Function0;
public interface Actions {
    int submit(int n, Supplier<String> action);
    int extension(Supplier<String> action);
    static int choose(Supplier<String> action) { return 1; }
    static <T> T choose(Function0<T> action) { return action.invoke(); }
}
// ===== file: Specialized.java =====
import java.util.function.Supplier;
public interface Specialized extends Supplier<String> {}
// ===== file: Use.kt =====
import java.util.function.Supplier
class Impl : Actions {
    override fun submit(n: Int, action: Supplier<String>): Int = n
    fun <T> submit(n: Int, action: () -> T): T = action()
    override fun extension(action: Supplier<String>): Int = 1
    fun String.extension(action: Supplier<String>): Int = length
    fun <T> String.extension(action: () -> T): T = action()
    fun checkExtension() = "x".extension { "value" }
}
fun interface KotlinAction { fun get(): String }
fun chooseKotlin(action: KotlinAction): Int = 1
fun <T> chooseKotlin(action: () -> T): T = action()
fun chooseReverse(action: Runnable): Int = 1
fun <T> chooseReverse(action: () -> T): T = action()
fun chooseMultiple(action: Supplier<String>): String = action.get()
fun chooseMultiple(action: Specialized): Int = 1
fun javaCall() = Actions.choose { "value" }
fun overrideCall(value: Impl) = value.submit(1) { "value" }
fun kotlinCall() = chooseKotlin { "value" }
fun reverseCall() = chooseReverse { "value" }
fun multipleCall() = chooseMultiple { "value" }
