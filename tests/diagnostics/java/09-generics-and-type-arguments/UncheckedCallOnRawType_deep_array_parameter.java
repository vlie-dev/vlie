//! tests: J09013 deep-array-parameter-through-raw-receiver
//! xlint: unchecked
//! verdict: javac 27.0.1.1 accept h=d34416ffcd66323b compiler.warn.unchecked.call.mbr.of.raw.type@12:21 compiler.warn.unchecked.call.mbr.of.raw.type@14:26
// An array parameter differs from its erasure even when its innermost
// element type occurs beyond 64 array dimensions (JLS 4.8, 10.1).
class DeepArrayBox<T> {
    void variable(T[][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][] value) {}
    void parameterized(DeepArrayBox<Object>[][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][] value) {}
    void fixed(Object[][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][][] value) {}

    void run(DeepArrayBox raw) {
        raw.variable(null);
//                  ^ J09013 deep-array-parameter-through-raw-receiver
        raw.parameterized(null);
//                       ^ J09013 deep-array-parameter-through-raw-receiver
        raw.fixed(null);
    }
}
