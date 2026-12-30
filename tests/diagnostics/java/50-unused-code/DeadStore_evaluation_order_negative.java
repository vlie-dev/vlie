//! tests: J50003 value-read
//! enable: J50002, J50003
//! expect: none
//! verdict: javac 27.0.1.1 accept h=1dbc47035a009ebc
// An array element's index is evaluated before the right-hand side writes
// `i`, so the initializer is read (JLS 15.26.1).
class DeadStore_evaluation_order_negative {
    int f(int[] a) {
        int i = 0;
        a[i] = (i = 1);
        return i;
    }
}
