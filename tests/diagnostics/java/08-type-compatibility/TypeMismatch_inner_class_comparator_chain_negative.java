//! tests: J08001 inner-class-comparator-chain
//! expect: none
//! verdict: javac 25.0.5 accept h=9a21553aa3f14316
import java.util.*; class X<A extends Comparable<A>, B extends Comparable<B>> { class P { A a() { return null; } B b() { return null; } } void m() { Comparator<P> c = Comparator.comparing(P::a).thenComparing(P::b); } }
