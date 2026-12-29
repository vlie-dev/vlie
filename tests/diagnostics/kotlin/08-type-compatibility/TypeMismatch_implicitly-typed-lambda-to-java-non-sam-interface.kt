//! verdict: kotlinc 2.4.20 reject h=66e97fab7fd58847 INITIALIZER_TYPE_MISMATCH@10:25 VALUE_PARAMETER_WITHOUT_EXPLICIT_TYPE@10:29 INITIALIZER_TYPE_MISMATCH@13:25 VALUE_PARAMETER_WITHOUT_EXPLICIT_TYPE@13:29
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
// A lambda with untyped parameters does not convert to a complete Java
// interface with zero or multiple abstract methods: K08001 reports the
// initializer mismatch and K10006 reports the untyped parameter.
import java.io.Serializable

fun f() {
    val s: Serializable = { value -> 1 }
                       // ^^^^^^^^^^^^^^ K08001 implicitly-typed-lambda-to-java-non-sam-interface
                         // ^^^^^ K10006 implicitly-typed-lambda-to-java-non-sam-interface
    val c: CharSequence = { value -> 1 }
                       // ^^^^^^^^^^^^^^ K08001 implicitly-typed-lambda-to-java-non-sam-interface
                         // ^^^^^ K10006 implicitly-typed-lambda-to-java-non-sam-interface
}
