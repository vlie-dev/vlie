//! verdict: javac 27.0.1.1 reject h=81d50decc1120a02 compiler.err.operator.cant.be.applied.1@4:19 compiler.err.operator.cant.be.applied.1@6:23 compiler.err.operator.cant.be.applied.1@8:22 compiler.err.operator.cant.be.applied.1@10:19
class P {
    void f(boolean z, String t, int i) {
        int a = i + z;
//                ^ J08008 binary-operand-types
        boolean b = z < 1;
//                    ^ J08008 binary-operand-types
        String u = t - 1;
//                   ^ J08008 binary-operand-types
        int d = z << 1;
//                ^^ J08008 binary-operand-types
    }
}
