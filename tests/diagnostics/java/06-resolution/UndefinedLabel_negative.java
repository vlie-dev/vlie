//! tests: J06002 enclosing-label
//! expect: none
//! verdict: javac 27.0.1.1 accept h=72d24ff04914aaf7
class Foo {
    void foo() {
        outer:
        for (;;) {
            for (;;) {
                if (hashCode() == 0) continue outer;
                break outer;
            }
        }
    }
}
