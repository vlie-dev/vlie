//! verdict: javac 27.0.1.1 reject h=7a75ce3b05dde0dd compiler.err.operator.cant.be.applied@4:17 compiler.err.operator.cant.be.applied@6:21 compiler.err.operator.cant.be.applied@8:20 compiler.err.operator.cant.be.applied@10:20
class P {
    void f(boolean z, String t, int i, double d) {
        int a = -z;
//              ^ J08008 unary-operand-types
        boolean b = !i;
//                  ^ J08008 unary-operand-types
        double e = ~d;
//                 ^ J08008 unary-operand-types
        String u = +t;
//                 ^ J08008 unary-operand-types
    }
}
