//! tests: J07001 outer-field-named-like-an-inner-class-method
//! expect: none
//! verdict: javac 27.0.1.1 accept h=f53a0c9a4413f365
class Outer {
    static int size = 3;

    class Inner {
        int size() { return 0; }

        int read() { return size + size(); }
    }
}
