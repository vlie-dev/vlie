//! tests: J08001 enum-constant-body-method
//! verdict: javac 27.0.1.1 reject h=0a16e366890a6fc6 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@7:24
enum Mode {
    FAST {
        @Override
        int speed() {
            int base = "fast";
//                     ^ J08001 enum-constant-body-method
            return base;
        }
    };

    int speed() {
        return 0;
    }
}
