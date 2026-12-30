//! verdict: kotlinc 2.5.0 reject h=839cb291c80f81a8 NONE_APPLICABLE@23:27
//! tests: K11002 inherited-provider-setter-arity
//! at: K46001@23:20 K46001@23:20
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
// ===== file: Bad.kt =====
import library.Api
fun invalid(provider: Api.Provider<String>) {
    Api.register { it.dir.set(provider, provider) } //~ K11002
}
