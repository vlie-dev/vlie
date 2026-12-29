//! expect: none
//! verdict: javac 27.0.1.1 accept h=3facdf8898c3c9e9
import java.util.*; class A { static class S<T extends String> { T p() { return null; } } void m(Optional<S<?>> o) { o.map(S::p).map(s -> s.length()); } }
