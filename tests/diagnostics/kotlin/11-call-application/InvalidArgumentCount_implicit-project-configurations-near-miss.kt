//! tests: K11002 implicit-project-configurations-near-miss
//! at: K46001@58:13 K46001@58:13 K46001@59:5
//! verdict: kotlinc 2.4.21 reject h=806c6990a66ad128 TOO_MANY_ARGUMENTS@58:59 NONE_APPLICABLE@59:20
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

fun Project.probeNearMiss() {
    val c = configurations.dependencyScope("foo") { }.get(1) //~ K11002
    configurations.named() //~ K11002
}
