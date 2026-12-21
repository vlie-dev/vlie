//! tests: J23003 jdk-method-throws-caught-type
//! expect: none
//! verdict: javac 25.0.5 accept h=99e740982e3092b7
class T {
    void f(java.io.Reader r) {
        try {
            r.close();
        } catch (java.io.IOException e) {
        }
    }
}
