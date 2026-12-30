//! tests: J20001 constant-if-branch
//! expect: none
//! verdict: javac 27.0.1.1 accept h=6cdeea89f896ade1
// JLS 14.21 makes the if-then statement the one deliberate exception to
// constant-condition reachability ("to allow conditional compilation"): the
// then-branch is reachable iff the `if` itself is, whatever the condition is.
class T {
    int f() {
        int x = 0;
        if (false) {
            x = 1;
        }
        if (true) {
            x = 2;
        } else {
            x = 3;
        }
        return x;
    }
}
