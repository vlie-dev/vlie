//! verdict: kotlinc 2.4.21 accept h=1d0f68aa5679a36d
//! language-version: 2.1
//! api-version: 2.1
//! at: K46001@44:5 K46001@45:9 K46001@46:9 K46001@47:9 K46001@50:57 K46001@51:41 K46001@51:64
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// ===== file: library/Api.java =====
package library;
import java.util.Set;
public interface Api {
    interface Provider<T> {}
    interface Property<T> extends Provider<T> {
        void set(T value);
        void set(Provider<? extends T> value);
    }
    interface ListProperty<T> extends Provider<Iterable<T>> {
        void set(Iterable<T> value);
        void set(Provider<? extends Iterable<T>> value);
    }
    interface RegularFile {}
    interface RegularFileProperty extends Property<RegularFile> {}
    interface Action<T> { void execute(T value); }
    interface Tasks {
        <T> void register(String name, Class<T> type, Action<? super T> action);
    }
    interface NamedCollection { Set<String> getNames(); }
    interface Project {
        Tasks getTasks();
        NamedCollection getConfigurations();
        Set<Project> getAllprojects();
        String getPath();
    }
}
// ===== file: Use.kt =====
import library.Api

abstract class Task {
    abstract val output: Api.RegularFileProperty
    abstract val sources: Api.ListProperty<String>
    abstract val flag: Api.Property<Boolean>
}
fun Api.Project.configureOutput(path: Api.Provider<Api.RegularFile>, source: Api.Provider<List<String>>) {
    tasks.register("task", Task::class.java) { task ->
        task.output.set(path)
        task.sources.set(source)
        task.flag.set(true)
    }
}
fun Api.Project.hasAbi(name: String): Boolean = name in configurations.names
fun Api.Project.paths(): List<String> = allprojects.map { p -> p.path }
