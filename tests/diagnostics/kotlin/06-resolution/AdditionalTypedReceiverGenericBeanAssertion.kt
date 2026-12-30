//! verdict: kotlinc 2.5.0 accept h=1019e38e2cf6aa1f
//! at: K46001@23:5 K46001@23:16
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// ===== file: library/Assertions.java =====
package library;
import java.util.List;
public class Assertions {
    public static <T> Assertion<T> assertThat(T value) { return null; }
    public static <E> ListAssertion<E> assertThat(List<? extends E> value) { return null; }
    public static <T> ClassAssertion assertThat(Class<T> value) { return null; }
    public static class Assertion<T> { public void isNull() {} public void isEqualTo(Object value) {} }
    public static class ClassAssertion extends Assertion<Class<?>> {}
    public static class ListAssertion<E> { public Assertion<E> singleElement() { return null; } }
    public static class Handler { public BeanType getBeanType() { return null; } }
    public static class BeanType { public Class<?> resolve() { return null; } }
}
// ===== file: Use.kt =====
import library.Assertions
import library.Assertions.assertThat
fun verify(handler: Assertions.Handler) {
    assertThat(handler.getBeanType().resolve()).isEqualTo(Int::class.java)
}
