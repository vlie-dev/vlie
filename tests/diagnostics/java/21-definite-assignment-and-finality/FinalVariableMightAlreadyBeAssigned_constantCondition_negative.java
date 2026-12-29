//! tests: J21002 assigned-on-each-constant-branch
//! expect: none
//! verdict: javac 27.0.1.1 accept h=bc73ce11770f57c1
class V {
    int f() {
        final int x;
        if (true) {
            x = 1;
        } else {
            x = 2;
        }
        return x;
    }
}
