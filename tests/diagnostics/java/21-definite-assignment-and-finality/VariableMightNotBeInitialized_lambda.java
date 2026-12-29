//! verdict: javac 27.0.1.1 reject h=d3df6da09b2db635 compiler.err.var.might.not.have.been.initialized@7:32 compiler.err.var.might.not.have.been.initialized@12:41 compiler.err.var.might.not.have.been.initialized@18:53
class N {
    void use(int i) {}

    void readUnassigned() {
        int x;
        Runnable r = () -> use(x);
//                             ^ J21001 lambda-reads-unassigned-outer-local
    }

    void lambdaLocal() {
        Runnable r = () -> { int y; use(y); };
//                                      ^ J21001 lambda-reads-own-unassigned-local
    }

    void nestedLambda() {
        int z;
        Runnable r = () -> { Runnable q = () -> use(z); };
//                                                  ^ J21001 nested-lambda-reads-unassigned-local
    }
}
