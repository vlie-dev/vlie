//! tests: K10006 java-sam-competing-object-overloads
//! verdict: kotlinc 2.4.20 reject h=c8671bae8168d53b CANNOT_INFER_VALUE_PARAMETER_TYPE@27:38
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// ===== file: j/Action.java =====
package j;
public interface Action<T> { void execute(T t); }
// ===== file: j/Task.java =====
package j;
public class Task { public String description; }
// ===== file: j/Tasks.java =====
package j;
public interface Tasks {
    <T extends Task> T register(String name, Class<T> type, Action<? super T> action);
    <T extends Task> T register(String name, Class<T> type, Object... args);
    void visit(Action<? super Task> action);
    void visit(Object closure);
    void objectOnly(Object closure);
}
// ===== file: Use.kt =====
import j.Task
import j.Tasks

fun register(t: Tasks) { t.register("x", Task::class.java) { task -> task.description = "" } } //~ K46001
fun visit(t: Tasks) { t.visit { task -> task.description = "" } } //~ K46001
fun noSam(t: Tasks) { t.objectOnly { task -> } } //~ K10006
