//! verdict: kotlinc 2.4.21 accept h=f694113f2b08ff61
//! language-version: 2.1
//! api-version: 2.1
//! at: K46001@30:5 K46001@30:5 K46001@32:5 K46001@32:5 K46001@34:5 K46001@34:5 K46001@36:5
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// ===== file: library/Assertions.java =====
package library;
public class Assertions {
    public interface Ordered {}
    public interface IterableSubject {
        Ordered containsExactlyElementsIn(Iterable<?> values);
        Ordered containsExactlyElementsIn(Object[] values);
        Ordered containsAtLeastElementsIn(Iterable<?> values);
        Ordered containsAtLeastElementsIn(Object[] values);
        void containsNoneIn(Iterable<?> values);
        void containsNoneIn(Object[] values);
    }
    public static IterableSubject assertThat(Iterable<?> actual) { return null; }
    public static Object assertThat(Object actual) { return null; }
}
// ===== file: Use.kt =====
import library.Assertions.assertThat
import library.Assertions.Ordered

enum class Outcome { SUCCESS, FAILURE }
class Task(val path: String, val outcome: Outcome)
fun exact(actual: List<Task>?, vararg expected: String): Ordered =
    assertThat(actual?.map { it.path }).containsExactlyElementsIn(expected)
fun atLeast(actual: List<Task>?, vararg expected: String): Ordered =
    assertThat(actual?.map { it.path }).containsAtLeastElementsIn(expected)
fun outcomes(actual: List<Task>?, vararg expected: Outcome): Ordered =
    assertThat(actual?.map { it.outcome }).containsExactlyElementsIn(expected)
fun none(actual: List<Task>?, vararg expected: String) {
    assertThat(actual?.map { it.path }).containsNoneIn(expected)
}
