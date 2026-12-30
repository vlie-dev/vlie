//! tests: J05012 varargs-after-array
//! tests: J05012 array-after-varargs
//! verdict: javac 27.0.1.1 reject h=2b887566f5bcca5f compiler.err.array.and.varargs@6:10 compiler.err.array.and.varargs@10:5
class Buffers {
    void fill(int[] values) {}
    void fill(int... values) {}
//~^ J05012 varargs-after-array

    Buffers(String... names) {}
    Buffers(String[] names) {}
//~^ J05012 array-after-varargs
}
