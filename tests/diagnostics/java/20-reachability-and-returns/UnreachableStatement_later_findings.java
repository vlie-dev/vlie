//! verdict: javac 27.0.1.1 reject h=abecd80689abc582 compiler.err.unreachable.stmt@7:13 compiler.err.var.might.not.have.been.initialized@10:16
class UnreachableStatement_later_findings {
    int f(boolean stop) {
        int value;
        if (stop) {
            return 0;
            value = 1;
         // ^ J20001 statement-after-return
        }
        return value;
            // ^ J21001
    }
}
