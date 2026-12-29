//! verdict: javac 27.0.1.1 reject h=dd30845dd971198b compiler.err.operator.cant.be.applied.1@4:11
class P {
    void f(boolean z) {
        z += 1;
//        ^^ J08008 compound-assignment
    }
}
