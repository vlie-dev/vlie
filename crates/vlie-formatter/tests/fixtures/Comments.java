// file header

/* leading block */
class A { // after class brace
    /** doc comment */
    void empty() {
        // dangling inside empty block
    }

    void f(int /* inline */ a, int b) {
        int x = 1; // trailing on x
        if (a > 0) {
            x = 2;
        }
        // before else
        else {
            x = 3;
        }
    }
}
// file footer
