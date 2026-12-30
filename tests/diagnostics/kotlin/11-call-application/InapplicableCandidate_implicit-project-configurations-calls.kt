//! tests: K11003 implicit-project-configurations-calls
//! at: K46001@58:13 K46001@58:13 K46001@59:5 K46001@64:17 K46001@64:17 K46001@65:9
//! verdict: kotlinc 2.4.21 accept h=2545c57e4643d9ee
//! language-version: 2.0
// ===== file: Action.java =====
public interface Action<T> {
    void execute(T t);
}
// ===== file: Closure.java =====
public class Closure {}
// ===== file: Provider.java =====
public interface Provider<T> {
    T get();
}
// ===== file: NamedDomainObjectProvider.java =====
public interface NamedDomainObjectProvider<T> extends Provider<T> {
    void configure(Action<? super T> action);
    String getName();
}
// ===== file: Spec.java =====
public interface Spec<T> {
    boolean isSatisfiedBy(T element);
}
// ===== file: NamedDomainObjectCollection.java =====
public interface NamedDomainObjectCollection<T> extends java.util.Collection<T> {
    NamedDomainObjectCollection<T> named(Spec<String> nameFilter);
    NamedDomainObjectProvider<T> named(String name);
    NamedDomainObjectProvider<T> named(String name, Action<? super T> configurationAction);
    <S extends T> NamedDomainObjectProvider<S> named(String name, Class<S> type);
    <S extends T> NamedDomainObjectProvider<S> named(String name, Class<S> type, Action<? super S> configurationAction);
}
// ===== file: Configuration.java =====
public interface Configuration {}
// ===== file: DependencyScopeConfiguration.java =====
public interface DependencyScopeConfiguration extends Configuration {}
// ===== file: ConfigurationContainer.java =====
public interface ConfigurationContainer extends NamedDomainObjectCollection<Configuration> {
    NamedDomainObjectProvider<DependencyScopeConfiguration> dependencyScope(String name);
    NamedDomainObjectProvider<DependencyScopeConfiguration> dependencyScope(String name, Action<? super DependencyScopeConfiguration> action);
}
// ===== file: Project.java =====
public interface Project {
    ConfigurationContainer getConfigurations();
    void configurations(Closure configureClosure);
}
// ===== file: Dsl.kt =====
package dsl

import NamedDomainObjectCollection
import NamedDomainObjectProvider

inline fun <reified T : Any> NamedDomainObjectCollection<in T>.named(name: String): NamedDomainObjectProvider<T> = TODO()
inline fun <reified T : Any> NamedDomainObjectCollection<in T>.named(name: String, noinline configuration: T.() -> Unit): NamedDomainObjectProvider<T> = TODO()
// ===== file: Use.kt =====
import dsl.named

fun Project.probe() {
    val c = configurations.dependencyScope("foo") { }.get()
    configurations.named("compileOnly") { }
}

abstract class SubProject : Project {
    fun probeMember() {
        val c = configurations.dependencyScope("bar") { }.get()
        configurations.named("runtimeOnly") { }
    }
}
