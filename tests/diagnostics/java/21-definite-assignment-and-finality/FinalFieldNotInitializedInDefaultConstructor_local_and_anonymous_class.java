//! tests: J21004 local-class-field
//! tests: J21004 anonymous-class-field
//! verdict: javac 27.0.1.1 reject h=d7ae0e6cf673c359 compiler.err.var.not.initialized.in.default.constructor@7:23 compiler.err.var.not.initialized.in.default.constructor@11:23
class Holder {
    Object make() {
        class Local {
            final int count;
//                    ^^^^^ J21004 local-class-field
        }
        return new Object() {
            final int size;
//                    ^^^^ J21004 anonymous-class-field
        };
    }
}
