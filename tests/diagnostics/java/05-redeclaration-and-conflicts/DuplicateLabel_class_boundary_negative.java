//! tests: J05004 class-boundary
//! expect: none
//! verdict: javac 27.0.1.1 accept h=8a279cad6fb5c1f4
class Foo {
    void f() {
        a: {
            Object o = new Object() {
                void f() { a: for (;;) { break a; } }
            };
            class Local {
                void f() { a: for (;;) { break a; } }
            }
        }
    }
}
