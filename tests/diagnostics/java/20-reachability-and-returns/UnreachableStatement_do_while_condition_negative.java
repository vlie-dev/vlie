//! tests: J20001 do-while-condition
//! expect: none
//! verdict: javac 27.0.1.1 accept h=79b6da3d0b165d4c
// JLS 14.21 is a rule about *statements*. A `do` loop's condition is an
// expression, not a statement, so it is never reported unreachable even when
// the body completes abruptly on every path and the condition is never
// evaluated.
class T {
    boolean f(int n) {
        do {
            if (n > 0) {
                break;
            }
            return false;
        } while (n > 1);
        return true;
    }
}
