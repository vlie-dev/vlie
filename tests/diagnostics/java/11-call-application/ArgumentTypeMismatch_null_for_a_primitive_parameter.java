//! tests: J11003 null-for-a-primitive-parameter
//! verdict: javac 27.0.1.1 reject h=9ba813b7e580e5b7 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@8:13
class Flags {
    static void set(boolean strict, Object value) {
    }

    static void use() {
        set(null, "x");
//          ^ J11003 null-for-a-primitive-parameter
    }
}
