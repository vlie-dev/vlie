//! verdict: javac 27.0.1.1 reject h=e04f195ce23a3498 compiler.err.cant.deref@4:28
class CannotDereferenceBinary {
    void f() {
        int n = "".length().hashCode();
//              ^ J08003 binary-primitive-return
    }
}
