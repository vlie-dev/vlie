//! verdict: javac 25.0.5 reject h=dd30845dd971198b compiler.err.operator.cant.be.applied.1@4:11
class P {
    void f(boolean z) {
        z += 1;
//        ^^ J08008 compound-assignment
    }
}
