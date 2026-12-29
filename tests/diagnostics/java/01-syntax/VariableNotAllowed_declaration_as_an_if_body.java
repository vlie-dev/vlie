//! verdict: javac 27.0.1.1 reject h=5044a0852c59d46c compiler.err.variable.not.allowed@4:23
class Bodies {
    void f(boolean flag) {
        if (flag) int count = 1;
//~^ J01077 declaration-as-an-if-body
    }
}
