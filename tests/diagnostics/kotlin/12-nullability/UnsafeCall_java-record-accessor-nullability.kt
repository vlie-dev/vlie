//! verdict: kotlinc 2.4.20 accept h=b09dd8e5984397c9
//! tests: K12004 java-record-accessor-nullability
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// ===== file: javax/annotation/Nullable.java =====
package javax.annotation;

import java.lang.annotation.ElementType;
import java.lang.annotation.Target;

@Target({ElementType.FIELD, ElementType.METHOD, ElementType.PARAMETER})
public @interface Nullable {}

// ===== file: Person.java =====
import javax.annotation.Nullable;
public record Person(@Nullable String nickname, @Nullable String... aliases) {}

// ===== file: usage.kt =====
fun nicknameLength(person: Person): Int {
    val nickname = person.nickname()
    return nickname.length //~ K46001 field-receiver
}

fun aliasCount(person: Person): Int {
    val aliases = person.aliases()
    return aliases.size //~ K46001 field-receiver
}
