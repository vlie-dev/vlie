//! verdict: kotlinc 2.5.0 reject h=c03926d13ee4ff5e OVERLOAD_RESOLUTION_AMBIGUITY@24:25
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
fun Scope.ambiguous() = platform(null) //~ K06008
