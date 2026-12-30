//! verdict: kotlinc 2.5.0 accept h=10bbc40dbb32a890
//! at: K46001@26:15 K46001@27:44 K46001@32:40 K46001@32:55 K46001@33:40 K46001@33:55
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
abstract class Delegate: Api {
    override fun platform(value: Any): String = ""
}
abstract class Scope: Delegate()
fun Scope.dependencies(catalog: Api.Catalog) {
    val bom = catalog.findLibrary("bom").get()
    val selected: Api.Provider<Api.Item> = platform(bom)
    val fallback: String = platform(1)
}
class Task(val output: Api.Provider<String>, val legend: Api.Provider<String>)
fun graph(task: Api.TaskProvider<Task>) {
    val output: Api.Provider<String> = task.flatMap { it.output }
    val legend: Api.Provider<String> = task.flatMap { it.legend }
}
