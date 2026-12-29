//! tests: J05004 class-boundary
//! expect: none
//! verdict: javac 25.0.5 accept h=8a279cad6fb5c1f4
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
