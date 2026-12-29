//! expect: none
//! verdict: javac 27.0.1.1 accept h=96bf570b96f9d8c4
// JLS 5.1.10 gives each capture the entire declared upper bound.
interface A { void a(); }
interface B { void b(); }
interface G<K extends A & B> { K get(); }
interface S<K extends A> { K get(); }
interface F<K extends Comparable<K> & Cloneable> { K get(); }

class WildcardReceiverCapturesMultiBound_negative {
    void read(G<?> g, S<?> s, F<?> f) {
        A first = g.get();
        B second = g.get();
        g.get().a();
        g.get().b();
        A single = s.get();
        Comparable<?> comparable = f.get();
        Cloneable cloneable = f.get();
    }
}
