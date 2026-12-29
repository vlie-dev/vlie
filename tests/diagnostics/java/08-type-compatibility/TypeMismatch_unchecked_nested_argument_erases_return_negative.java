//! tests: J08001 unchecked-nested-argument-erases-return
//! expect: none
//! verdict: javac 27.0.1.1 accept h=be9433757ec533c3
class T2<A, B> {} class A { <K, V> java.util.stream.Stream<K> p(java.util.List<T2<K, V>> l) { return null; } java.util.stream.Stream<String> m() { return p(java.util.Arrays.asList(new T2())).sorted(); } }
