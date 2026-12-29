//! tests: J23001 instance-initializer-not-declared-by-every-constructor
//! verdict: javac 27.0.1.1 reject h=249204321b3a4fe7 compiler.err.unreported.exception.need.to.catch.or.throw@10:41
class Session {
    Session() throws Exception {}

    Session(int timeout) throws InterruptedException {}

    // The second constructor doesn't declare `IOException`.
    {
        if (Boolean.getBoolean("fail")) throw new java.io.IOException();
//~^ J23001 instance-initializer-not-declared-by-every-constructor
    }
}
