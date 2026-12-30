//! verdict: javac 27.0.1.1 reject h=769e85fb01b056a4 compiler.err.unreachable.stmt@8:9 compiler.err.var.might.not.have.been.initialized@11:9
// A local the dead code after `return` declares is read there before it is
// assigned; the dead code starts with every earlier local assigned (JLS 16).
class VariableMightNotBeInitialized_read_in_unreachable_code {
    int f(boolean c) {
        int before;
        return 1;
        before++;
//      ^ J20001 statement-after-return
        int x;
        x++;
//      ^ J21001 read-in-unreachable-code
    }
}
