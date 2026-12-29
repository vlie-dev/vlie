//! expect: none
//! verdict: javac 27.0.1.1 accept h=61931b1469918418
import java.util.*; import java.util.function.*; class A { void s(List<String> r) {} static <T> List<T> c(Iterable<? extends Collection<T>> l) { return null; } static <T> List<T> c(List<List<? extends T>> l) { return null; } static <T, V> List<V> map(Collection<? extends T> i, Function<T, V> f) { return null; } void m(Set<String> x) { s(c(map(x, (Function<String, List<String>>) q -> null))); } }
