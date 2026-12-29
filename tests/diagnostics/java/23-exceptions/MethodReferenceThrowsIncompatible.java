//! verdict: javac 27.0.1.1 reject h=d546afb67ab8be21 compiler.err.incompatible.thrown.types.in.mref@7:17 compiler.err.incompatible.thrown.types.in.mref@9:22
import java.io.IOException;
class T {
    interface SAM { void m(); }
    static void q() throws IOException { }
    void p() {
        SAM s = T::q;
//              ^^^^ J23007 method-reference-throws-checked
        Runnable r = T::q;
//                   ^^^^ J23007 method-reference-throws-checked
    }
}
