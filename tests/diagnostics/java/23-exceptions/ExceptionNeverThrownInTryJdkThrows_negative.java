//! tests: J23003 jdk-method-throws-caught-type
//! expect: none
//! verdict: javac 27.0.1.1 accept h=99e740982e3092b7
class T {
    void f(java.io.Reader r) {
        try {
            r.close();
        } catch (java.io.IOException e) {
        }
    }
}
