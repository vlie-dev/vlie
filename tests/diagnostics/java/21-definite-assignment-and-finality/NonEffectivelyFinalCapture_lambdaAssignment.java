//! verdict: javac 27.0.1.1 reject h=1407d4bea46a4844 compiler.err.cant.ref.non.effectively.final.var(compiler.misc.lambda,-)@5:30
class N {
    void writeOuter() {
        int x = 0;
        Runnable r = () -> { x = 1; };
//                           ^ J21007 lambda-assigns-outer-local
    }
}
