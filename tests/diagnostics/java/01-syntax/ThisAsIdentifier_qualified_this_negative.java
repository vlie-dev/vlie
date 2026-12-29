//! tests: J01099 qualified-this
//! expect: none
//! verdict: javac 27.0.1.1 accept h=fea7113ef5288bfd
// After a name, `this` is a qualified `this` (JLS 15.8.4), not a selected name.
class Outer {
    int value;

    class Inner {
        int read() {
            return Outer.this.value;
        }
    }
}
