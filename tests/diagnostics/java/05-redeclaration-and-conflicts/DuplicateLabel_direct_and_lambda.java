//! tests: J05004 nested-same-label
//! verdict: javac 27.0.1.1 reject h=c6c759475b0be806 compiler.err.label.already.in.use@5:12 compiler.err.label.already.in.use@11:17
class Foo {
    void direct() {
        a: a: for (;;) { break a; }
        //~^ J05004 nested-same-label
    }
    void lambda() {
        a: {
            Runnable r = () -> {
                a: for (;;) { break a; }
                //~^ J05004 nested-same-label
            };
        }
    }
}
