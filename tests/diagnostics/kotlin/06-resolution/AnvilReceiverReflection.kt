//! verdict: kotlinc 2.4.21 accept h=72e2f890fef25751
//! language-version: 2.0
//! api-version: 2.0
//! at: K46001@30:9 K46001@31:9 K46001@32:9 K46001@32:20 K46001@34:5 K46001@35:5 K46001@36:5
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// ===== file: library/ReflectionApi.java =====
package library;
public class ReflectionApi {
    public interface BooleanSubject { void isTrue(); }
    public interface Subject { void isEqualTo(Object expected); void containsExactly(Object... values); }
    public @interface Named { String value(); }
    public static BooleanSubject assertThat(boolean value) { return null; }
    public static Subject assertThat(Object value) { return null; }
}
// ===== file: Use.kt =====

import java.lang.reflect.Member
import java.lang.reflect.Method
import java.lang.reflect.Modifier
import library.ReflectionApi.Named
import kotlin.reflect.KClass
import library.ReflectionApi.assertThat
internal val Member.isAbstract: Boolean get() = Modifier.isAbstract(modifiers)
internal val Class<*>.origin: KClass<*>? get() = null
internal val Class<*>.scope: KClass<*> get() = Any::class
fun reflection(method: Method, named: Named, clazz: Class<*>) {
    with(method) {
        assertThat(returnType).isEqualTo(clazz)
        assertThat(isAbstract).isTrue()
        assertThat(parameterTypes.toList()).containsExactly(clazz)
    }
    assertThat(named.value).isEqualTo("a")
    assertThat(clazz.origin?.java).isEqualTo(clazz)
    assertThat(clazz.scope).isEqualTo(Any::class)
}
