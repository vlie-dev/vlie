//! verdict: kotlinc 2.4.20 reject h=40a51ae79bdcfbe0 UNSAFE_CALL@22:20 UNSAFE_CALL@27:19
//! tests: K12004 binary-record-accessor
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// ===== file: classpath/lib/javax/annotation/Nullable.java =====
package javax.annotation;

import java.lang.annotation.ElementType;
import java.lang.annotation.Target;

@Target({ElementType.FIELD, ElementType.METHOD, ElementType.PARAMETER})
public @interface Nullable {}

// ===== file: classpath/lib/Person.java =====
import javax.annotation.Nullable;
public record Person(@Nullable String nickname, @Nullable String... aliases) {}

// ===== file: usage.kt =====
fun nicknameLength(person: Person): Int {
    val nickname = person.nickname()
    return nickname.length //~ K12004
}

fun aliasCount(person: Person): Int {
    val aliases = person.aliases()
    return aliases.size //~ K12004
}
