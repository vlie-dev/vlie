//! verdict: javac 27.0.1.1 reject h=fa7cfb4c9d941a49 compiler.err.cant.ref.non.effectively.final.var(compiler.misc.inner.cls,-)@10:21 compiler.err.cant.ref.non.effectively.final.var(compiler.misc.inner.cls,-)@20:17
class N {
    void use(int i) {}

    void reassignedThenCaptured() {
        int a = 0;
        a = 1;
        Runnable r = new Runnable() {
            public void run() {
                use(a);
//                  ^ J21007 inner-class-reads-reassigned-local
            }
        };
    }

    void assignedInside() {
        int b = 0;
        Runnable r = new Runnable() {
            public void run() {
                b = 2;
//              ^ J21007 inner-class-assigns-outer-local
            }
        };
    }
}
