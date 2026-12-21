//! tests: J08001 generic-call-in-if-condition-target-boolean
//! expect: none
//! verdict: javac 25.0.5 accept h=a2bcf6431c7307ed
class Mock {
    <T> T getArg(int i) { return null; }
    int check(Mock m) {
        if (m.getArg(0)) {
            return 1;
        }
        return 0;
    }
}
