//! tests: J20008 loop-left-by-break-or-condition
//! expect: none
//! xlint: finally
//! verdict: javac 27.0.1.1 accept h=80002ed0b748580a
class Cleanup {
    int i;

    int labeledBreak() {
        try {
            return 1;
        } finally {
            outer:
            while (true) {
                while (true) {
                    break outer;
                }
            }
        }
    }

    int counted(int n) {
        try {
            return 1;
        } finally {
            while (i < n) {
                i++;
            }
        }
    }
}
