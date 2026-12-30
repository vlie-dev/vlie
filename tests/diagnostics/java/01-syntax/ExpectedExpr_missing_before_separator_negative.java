//! tests: J01008 positions-that-may-stay-empty
//! tests: J01008 parenthesized-name-before-delimiter
//! expect: none
//! verdict: javac 27.0.1.1 accept h=645b338963e7d97a
class A {
    int[] empty = {,};
    int[] trailing = {1, 2,};
    void parenthesized(int a, int b) {
        int Object = 1;
        int name = (Object) ;
        boolean order = (a < b);
        int negated = (a) - b;
    }
    void m(int... values) {
        for (;;) {
            m();
            return;
        }
    }
}
