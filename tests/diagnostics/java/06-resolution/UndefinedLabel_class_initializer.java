//! tests: J06002 label-outside-class-body
//! verdict: javac 27.0.1.1 reject h=dc067000accf362f compiler.err.undef.label@7:47 compiler.err.undef.label@11:47
class Foo {
    void f() {
        a: {
            Object o = new Object() {
                { if (System.nanoTime() == 0) break a; }
                //~^ J06002 label-outside-class-body
            };
            class Local {
                { if (System.nanoTime() == 0) continue a; }
                //~^ J06002 label-outside-class-body
            }
        }
    }
}
