//! tests: J08001 enclosing-generic-inner-class-swapped-args
//! expect: none
//! verdict: javac 25.0.5 accept h=6de790ccebcb931b
class BidiTest<K, V> {
    K[] getKeys() { return null; }
    V[] getValues() { return null; }
    class Inverse extends BidiTest<V, K> {
        final BidiTest<K, V> main;
        Inverse(BidiTest<K, V> main) { this.main = main; }
        @Override
        V[] getKeys() { return main.getValues(); }
        @Override
        K[] getValues() { return main.getKeys(); }
    }
}
