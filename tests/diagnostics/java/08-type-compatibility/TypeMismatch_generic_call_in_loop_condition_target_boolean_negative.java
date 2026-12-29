//! tests: J08001 generic-call-in-loop-condition-target-boolean
//! expect: none
//! verdict: javac 27.0.1.1 accept h=fc59bd562524a310
// A loop's condition has target type `boolean` as an `if`'s has, so each
// `getArg` infers `T` as `Boolean` and unboxes.
class Mock {
    <T> T getArg(int i) { return null; }
    void spin(Mock m) {
        while (m.getArg(0)) {
        }
        do {
        } while (m.getArg(1));
        for (; m.getArg(2); ) {
        }
    }
}
