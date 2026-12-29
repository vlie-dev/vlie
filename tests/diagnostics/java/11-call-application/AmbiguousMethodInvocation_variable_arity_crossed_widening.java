//! verdict: javac 27.0.1.1 reject h=08f32ffd8c13e403 compiler.err.ref.ambiguous@8:9
class Crossed {
    static void pick(int first, long... rest) {}

    static void pick(long first, int... rest) {}

    void use() {
        pick(1, 2);
//~^ J11006 variable-arity-crossed-widening
    }
}
