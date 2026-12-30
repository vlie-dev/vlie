//! verdict: kotlinc 2.5.0 accept h=efe623a1e36ed1d0
//! at: K46001@23:20 K46001@23:20 K46001@25:39 K46001@25:39
//! tests: K11002 inherited-provider-setter-valid
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// ===== file: library/Api.java =====
package library;
public final class Api {
    public interface Provider<T> {}
    public interface Property<T> {
        void set(T value);
        void set(Provider<? extends T> value);
    }
    public interface DirectoryProperty extends Property<String> {}
    public interface Task { DirectoryProperty getDir(); }
    public interface Action<T> { void execute(T target); }
    public static void register(Action<Task> action) {}
}
// ===== file: Use.kt =====
import library.Api
fun configure(provider: Api.Provider<String>) {
    Api.register { it.dir.set(provider) }
}
fun configureValue() { Api.register { it.dir.set("directory") } }
