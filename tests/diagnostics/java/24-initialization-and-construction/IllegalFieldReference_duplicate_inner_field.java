//! tests: J05006 two-fields-of-one-name
//! verdict: javac 27.0.1.1 reject h=d5e3f10a63454c5a compiler.err.already.defined(-,kindname.variable)@8:17
class C {
    void run() {
        class L {
            int a = 1;
            int b = 2;
            int a = b;
//              ^ J05006 two-fields-of-one-name
        }
    }
}
