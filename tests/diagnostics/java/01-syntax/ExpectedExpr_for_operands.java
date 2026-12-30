//! verdict: javac 27.0.1.1 reject h=4db3b7fb58fbbda5 compiler.err.illegal.start.of.expr@6:22 compiler.err.illegal.start.of.expr@7:24 compiler.err.illegal.start.of.expr@8:21 compiler.err.unreachable.stmt@9:9 compiler.err.illegal.start.of.expr@9:14 compiler.err.unreachable.stmt@10:9 compiler.err.illegal.start.of.expr@10:22 compiler.err.unreachable.stmt@11:9 compiler.err.illegal.start.of.expr@11:20 compiler.err.illegal.start.of.expr@12:23 compiler.err.unreachable.stmt@13:9 compiler.err.illegal.start.of.expr@13:18 compiler.err.unreachable.stmt@14:9 compiler.err.illegal.start.of.expr@14:16
// Each list of a `for` header and the iterable of an enhanced one report the
// expression they lack once, and the loop and what follows it are kept.
class Loops {
    void loops(int[] xs, int i) {
        for (int x : ) {} //~ J01008 missing-for-operand
        for (int x[] : ) {} //~ J01008 missing-for-operand
        for (i = 0, ; ; ) {} //~ J01008 missing-for-operand
        for (, i = 0; ; ) {} //~ J01008 missing-for-operand
        for (int j = ; ; ) {} //~ J01008 missing-for-operand
        for (; i < ; ) {} //~ J01008 missing-for-operand
        for (; ; i++, ) {} //~ J01008 missing-for-operand
        for (; ; , i++) {} //~ J01008 missing-for-operand
        for (; ) {} //~ J01008 missing-for-operand
        int kept = i;
    }

    void complete(int[] xs, int i) {
        for (int x : xs) {}
        for (i = 0, i++; i < 1; i++, i++) {}
        for (; ; ) {}
    }
}
