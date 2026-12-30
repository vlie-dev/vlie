//! verdict: kotlinc 2.5.0 reject h=73dd8d6089e67048 UNRESOLVED_REFERENCE@25:32
//! tests: K06004 unresolved-member-call
//! at: K46001@24:40 K46001@24:55 K46001@25:20
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// ===== file: library/Api.java =====
package library;
public interface Api {
    interface Item {}
    interface Provider<T> { T get(); }
    interface Convertible<T> { Provider<T> asProvider(); }
    String platform(Object value);
    default Provider<Item> platform(Provider<Item> value) { return value; }
    default Provider<Item> platform(Convertible<Item> value) { return value.asProvider(); }
    interface Catalog { java.util.Optional<Provider<Item>> findLibrary(String name); }
    interface Transformer<R,T> { R transform(T value); }
    interface TaskProvider<T> { <R> Provider<R> flatMap(Transformer<? extends Provider<? extends R>, ? super T> f); }
}
// ===== file: Use.kt =====
import library.Api
class Task(val output: Api.Provider<String>)
fun graph(task: Api.TaskProvider<Task>) {
    val output: Api.Provider<String> = task.flatMap { it.output }
    task.flatMap { it.output }.missing() //~ K06004
}
