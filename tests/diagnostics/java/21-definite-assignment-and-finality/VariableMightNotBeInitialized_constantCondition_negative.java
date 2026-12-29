//! tests: J21001 assigned-under-constant-condition
//! expect: none
//! verdict: javac 27.0.1.1 accept h=5d42514bc1618cd1
class V {
    static final boolean DEBUG = false;

    int f() {
        int x;
        if (true) x = 1;
        return x;
    }

    int g() {
        int y;
        if (DEBUG) {
        } else {
            y = 2;
        }
        return y;
    }

    int h(boolean c) {
        int z;
        if (false && c) {
        } else {
            z = 3;
        }
        return z;
    }
}
