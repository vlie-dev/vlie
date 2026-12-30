//! tests: J11003 null-for-a-type-argument-inferred-from-a-boxed-literal
//! expect: none
//! verdict: javac 27.0.1.1 accept h=96424c34430a062e
class Seq<T> {
    static <T> Seq<T> of(T first) { return new Seq<>(); }

    Seq<T> insert(int index, T element) { return this; }

    static void use() {
        Seq.of(1).insert(0, null);
        Seq.of('c').insert(0, null).insert(1, 'd');
    }
}
