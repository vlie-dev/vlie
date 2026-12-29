//! verdict: javac 27.0.1.1 reject h=d00cc7bbaa3d3e90 compiler.err.cant.ref.non.effectively.final.var(compiler.misc.inner.cls,-)@12:17
// A lambda reads a local that only a local class assigns. javac reports the
// assignment alone, and the lambda's read draws no second report.
class T {
    void use(int i) {}

    void m() {
        int n = 0;
        Runnable r = () -> use(n);
        class C {
            void run() {
                n = 1;
//              ^ J21007 inner-class-assigns-outer-local
            }
        }
    }
}
