//! tests: J01073 for-statement-expressions
//! expect: none
//! verdict: javac 27.0.1.1 accept h=724b10310d2e93e0
// A `for` takes every statement expression, several of them, a local
// variable declaration in their place, or nothing.
class ForStatementExpressions {
    void step() {}

    void loops(int x, int[] a) {
        for (x = 1, x += 2, ++x, x--; x < 9; step(), this.step(), new Object()) {}
        for (int i = 0, j = 1; i < j; i++, a[j] = i) {}
        for (; x < 9; --x) {}
        for (x++; ; ) { break; }
        for (; ; ) { break; }
    }
}
