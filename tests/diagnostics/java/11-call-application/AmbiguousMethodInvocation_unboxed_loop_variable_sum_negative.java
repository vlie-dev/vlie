//! tests: J11006 unboxed-loop-variable-sum
//! expect: none
//! verdict: javac 27.0.1.1 accept h=311b0964f2406a69
import java.util.Arrays;

class Asserts {
    static void assertEquals(Object expected, Object actual) {}

    static void assertEquals(long expected, long actual) {}

    static void assertEquals(int expected, int actual) {}

    static void assertEquals(short expected, short actual) {}

    static void assertEquals(char expected, char actual) {}

    static void assertEquals(byte expected, byte actual) {}

    static void assertEquals(boolean expected, boolean actual) {}

    static int log2(double x) {
        return 0;
    }

    static void check() {
        for (int exp : Arrays.asList(-1, 0, 1)) {
            assertEquals(exp + 1, log2(exp));
            assertEquals(exp, log2(exp));
        }
    }
}
