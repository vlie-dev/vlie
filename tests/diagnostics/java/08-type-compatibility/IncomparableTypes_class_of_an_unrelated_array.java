//! tests: J08005 class-of-an-unrelated-array
//! verdict: javac 27.0.1.1 reject h=f34b2099e9712ed9 compiler.err.incomparable.types@5:29 compiler.err.incomparable.types@10:29
class ArrayMismatch {
    static boolean mismatch(String[] a) {
        return a.getClass() == Integer[].class;
            // ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^ J08005 class-of-an-unrelated-array
    }

    static <T extends Number> boolean bounded(T[] a) {
        return a.getClass() == String[].class;
            // ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^ J08005 class-of-an-unrelated-array
    }
}
