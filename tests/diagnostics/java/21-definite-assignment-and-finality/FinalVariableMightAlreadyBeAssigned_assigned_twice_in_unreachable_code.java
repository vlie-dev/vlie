//! verdict: javac 27.0.1.1 reject h=16291aa7b11cb645 compiler.err.unreachable.stmt@6:19 compiler.err.var.might.already.be.assigned@9:9
// A blank `final` the dead code declares is assigned twice there.
class FinalVariableMightAlreadyBeAssigned_assigned_twice_in_unreachable_code {
    void f() {
        return;
        final int y;
//                ^ J20001 statement-after-return
        y = 1;
        y = 2;
//      ^ J21002 assigned-twice-in-unreachable-code
    }
}
