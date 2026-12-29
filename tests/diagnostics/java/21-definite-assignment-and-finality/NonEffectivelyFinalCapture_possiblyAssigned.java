//! verdict: javac 27.0.1.1 reject h=158ba9f61b6097b9 compiler.err.cant.ref.non.effectively.final.var(compiler.misc.lambda,-)@10:32 compiler.err.cant.ref.non.effectively.final.var(compiler.misc.lambda,-)@16:53
class T {
    boolean c() { return true; }
    void use(int i) {}

    void assignedAfterBranch() {
        int u;
        if (c()) { u = 1; }
        u = 2;
        Runnable r = () -> use(u);
//                             ^ J21007 assigned-where-possibly-assigned
    }

    void assignedInLoop() {
        int w;
        while (c()) { w = 1; Runnable r = () -> use(w); }
//                                                  ^ J21007 assigned-in-loop
    }
}
