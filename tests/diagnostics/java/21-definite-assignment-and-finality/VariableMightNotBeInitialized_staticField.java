//! verdict: javac 25.0.5 reject h=602a74cd789ef078 compiler.err.var.might.not.have.been.initialized@4:22
class H {
    static final int S;
    static final int T;
//                   ^ J21001 static-field-unassigned
    static { S = 1; }
}
