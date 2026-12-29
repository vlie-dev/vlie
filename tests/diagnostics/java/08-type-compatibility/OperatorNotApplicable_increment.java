//! verdict: javac 27.0.1.1 reject h=0ccfa0229fb98731 compiler.err.operator.cant.be.applied@4:10 compiler.err.operator.cant.be.applied@6:9
class P {
    void f(boolean z) {
        z++;
//       ^^ J08008 increment
        --z;
//      ^^ J08008 increment
    }
}
