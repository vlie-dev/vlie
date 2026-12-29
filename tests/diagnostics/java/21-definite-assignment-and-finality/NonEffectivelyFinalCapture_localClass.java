//! verdict: javac 27.0.1.1 reject h=f7c9fb075f875259 compiler.err.cant.ref.non.effectively.final.var(compiler.misc.inner.cls,-)@10:21
class N {
    void use(int i) {}

    void m() {
        int b = 0;
        b = 1;
        class L {
            void run() {
                use(b);
//                  ^ J21007 local-class-reads-reassigned-local
            }
        }
    }
}
