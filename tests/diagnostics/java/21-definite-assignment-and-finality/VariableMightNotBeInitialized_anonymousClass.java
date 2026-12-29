//! verdict: javac 27.0.1.1 reject h=3bf7a3bcba0d8b92 compiler.err.var.might.not.have.been.initialized@9:21
class N {
    void use(int i) {}

    void unassignedAtCreation() {
        int x;
        Runnable r = new Runnable() {
            public void run() {
                use(x);
//                  ^ J21001 inner-class-reads-unassigned-local
            }
        };
        x = 1;
    }
}
