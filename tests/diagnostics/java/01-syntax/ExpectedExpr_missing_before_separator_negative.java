//! expect: none
//! verdict: javac 25.0.5 accept h=c8779ff4d7cbf6b8
class A {
    int[] empty = {,};
    int[] trailing = {1, 2,};
    void m(int... values) {
        for (;;) {
            m();
            return;
        }
    }
}
