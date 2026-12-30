//! verdict: javac 27.0.1.1 reject h=d23833a5a273d01f compiler.err.missing.ret.stmt@6:9
class M {
    static class Nested {
        int missingReturn(boolean c) {
            if (c) return 1;
        }
//      ^ J20003 member-class-method-falls-off
    }
}
