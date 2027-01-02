//! tests: J01073 for-operand
//! verdict: javac 27.0.1.1 reject h=bd3144c45c6ebbb9 compiler.err.not.stmt@7:16 compiler.err.not.stmt@9:14 compiler.err.not.stmt@11:22 compiler.err.not.stmt@13:14 compiler.err.not.stmt@18:25 compiler.err.not.stmt@20:28 compiler.err.not.stmt@20:32 compiler.err.not.stmt@23:23 compiler.err.not.stmt@25:23
// Each operand of a `for`'s initialization and update is a statement
// expression, as an expression statement is (JLS 14.14.1).
class ForOperands {
    void initialization(int x, int[] a) {
        for (x + 1; ; ) { break; }
//           ^ J01073
        for (x; ; ) { break; }
//           ^ J01073
        for (x = 1, a[0], x++; ; ) { break; }
//                  ^ J01073
        for ((x = 1); ; ) { break; }
//           ^ J01073
    }

    void update(int x, int[] a) {
        for (; x < 9; x + 1) {}
//                    ^ J01073
        for (; x < 9; x++, -x, 2) {}
//                         ^ J01073
//                             ^ J01073
        for (; x < 9; (x++)) {}
//                    ^ J01073
        for (; x < 9; new int[1]) {}
//                    ^ J01073
    }
}
