//! verdict: javac 27.0.1.1 reject h=04161c27d305288f compiler.err.not.loop.label@5:25
class Foo {
    void f(int[] values) {
        A: B: for (int v : values) {
            if (v == 2) continue A;
//                      ^^^^^^^^^^^ J19009 continue-to-outer-of-two-labels
        }
    }
}
