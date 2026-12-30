//! verdict: kotlinc 2.5.0 accept h=cda9054201e0d01c
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
// ===== file: CustomSam.java =====
public interface CustomSam<T, R> {
    R run(T value);
}
// ===== file: Use.kt =====
import java.util.function.Function

fun String.extLen(): Int = length
fun takeCustom(f: CustomSam<String, Int>): Int = f.run("hi") //~ K46001
fun takeJdk(f: Function<String, Int>): Int = f.apply("hi")

fun use(): Int =
    takeCustom(String::length) +
        takeCustom(String::extLen) +
        takeJdk(String::length) +
        takeJdk(String::extLen)
