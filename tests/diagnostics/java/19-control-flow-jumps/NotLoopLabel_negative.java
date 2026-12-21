//! tests: J19009 continue-to-labeled-loop
//! expect: none
//! verdict: javac 25.0.5 accept h=f88c9ff1ad6072c8
class Foo {
    void f(int[] values) {
        A: B: for (int v : values) {
            if (v == 3) continue B;
        }
        L: while (values.length > 0) {
            continue L;
        }
    }
}
