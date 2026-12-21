//! tests: J06002 enclosing-label
//! expect: none
//! verdict: javac 25.0.5 accept h=72d24ff04914aaf7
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
