//! tests: J01001 after-a-checked-expression
//! verdict: javac 27.0.1.1 reject h=b52a4c43cd4c2423 compiler.err.illegal.array.creation.both.dimension.and.initialization@9:30 compiler.err.expected@9:33 compiler.err.generic.array.creation@12:20 compiler.err.cannot.create.array.with.diamond@12:28 compiler.err.expected@12:33 compiler.err.illegal.start.of.expr@16:28 compiler.err.expected@16:31 compiler.err.expected@24:14
import java.util.List;

class C {
    static <T> T f() { return null; }

    void m() {
        int[] a = new int[2] {1}
//                           ^ J01078
//                              ^ J01001 after-a-checked-expression
        Object b = new List<>[1]
//                 ^ J09006
//                         ^ J01080
//                              ^ J01001 after-a-checked-expression
        String c = <String>f()
//                 ^ J01092
//                            ^ J01001 after-a-checked-expression
        int d = 1;
    }
}

record R(int p) {
    int q = 1
//           ^ J01001 after-a-checked-expression
}
