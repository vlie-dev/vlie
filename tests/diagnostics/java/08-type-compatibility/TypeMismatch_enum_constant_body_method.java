//! tests: J08001 enum-constant-body-method
//! verdict: javac 25.0.5 reject h=0a16e366890a6fc6 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@7:24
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
