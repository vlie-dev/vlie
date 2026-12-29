//! verdict: kotlinc 2.4.20 accept h=174bc25d23b1fc5c
//! expect: none
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
// ===== file: CustomSam.java =====
public interface CustomSam<T, R> {
    R run(T value);
}
// ===== file: Use.kt =====
import java.util.function.Function

fun String.extLen(): Int = length
fun takeCustom(f: CustomSam<String, Int>): Int = f.run("hi")
fun takeJdk(f: Function<String, Int>): Int = f.apply("hi")

fun use(): Int =
    takeCustom(String::length) +
        takeCustom(String::extLen) +
        takeJdk(String::length) +
        takeJdk(String::extLen)
