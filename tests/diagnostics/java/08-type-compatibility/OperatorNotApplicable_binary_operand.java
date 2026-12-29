//! verdict: javac 27.0.1.1 reject h=dc83559f2cdfad44 compiler.err.operator.cant.be.applied.1@4:30 compiler.err.operator.cant.be.applied.1@6:35
class OperatorNotApplicableBinary {
    void f() {
        int n = Boolean.TRUE + 1;
//                           ^ J08008 binary-operand
        int m = String.valueOf(1) - 1;
//                                ^ J08008 binary-operand
    }
}
