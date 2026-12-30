//! tests: J50003 value-read
//! expect: none
//! enable: J50003
//! verdict: javac 27.0.1.1 accept h=618f47f1e79bbbba
// Each value is read on some path: after a branch, in the next loop
// iteration, by a catch or finally, or by a lambda that captures it.
class DeadStore_live_negative {
    void g() {}

    int f(boolean c, int n) {
        int x = 0;
        if (c) {
            x = 1;
        }
        int sum = 0;
        for (int i = 0; i < n; i++) {
            sum = sum + i;
        }
        int seen = 0;
        try {
            seen = 1;
            g();
            seen = 2;
        } catch (RuntimeException e) {
            return seen + e.hashCode();
        }
        int last;
        try {
            if (c) {
                return 1;
            }
        } finally {
            last = 2;
        }
        return x + sum + seen + last;
    }
}
