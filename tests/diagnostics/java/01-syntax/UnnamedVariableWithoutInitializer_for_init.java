//! verdict: javac 27.0.1.1 reject h=7c88e911a84e6a31 compiler.err.expected@4:19
class ForInitUnnamed {
    void f() {
        for (int _; ; ) {
//~^ J01094 unnamed-for-init-without-initializer
            break;
        }
    }
}
