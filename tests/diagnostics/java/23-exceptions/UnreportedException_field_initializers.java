//! tests: J23001 static-field-initializer
//! tests: J23001 instance-field-initializer
//! verdict: javac 27.0.1.1 reject h=fb62dcd10ea5198a compiler.err.unreported.exception.need.to.catch.or.throw@5:29 compiler.err.unreported.exception.need.to.catch.or.throw@7:19
class Pool {
    static int shared = open();
//~^ J23001 static-field-initializer
    int own = open();
//~^ J23001 instance-field-initializer

    static int open() throws java.io.IOException { return 1; }
}
