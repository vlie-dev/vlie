//! tests: J20001 for-update
//! expect: none
//! varies: only `continue` reaches the update, an assignment with operands
//! verdict: javac 27.0.1.1 accept h=2b4efe4f0625a0ac
class T {
    void f(int n) {
        for (int i = 0; i < n; i = i + 1) {
            if (i > 2) {
                continue;
            }
            return;
        }
    }
}
