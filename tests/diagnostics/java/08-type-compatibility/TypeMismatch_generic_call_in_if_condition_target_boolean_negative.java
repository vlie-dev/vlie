//! tests: J08001 generic-call-in-if-condition-target-boolean
//! expect: none
//! verdict: javac 27.0.1.1 accept h=a2bcf6431c7307ed
class Mock {
    <T> T getArg(int i) { return null; }
    int check(Mock m) {
        if (m.getArg(0)) {
            return 1;
        }
        return 0;
    }
}
