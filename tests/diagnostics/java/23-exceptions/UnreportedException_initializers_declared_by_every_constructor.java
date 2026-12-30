//! tests: J23001 instance-initializer-declared-by-every-constructor
//! tests: J23001 instance-field-initializer-declared-by-every-constructor
//! expect: none
//! verdict: javac 27.0.1.1 accept h=cecd17fde2e8980a
class Session {
    Session() throws Exception {}

    Session(int timeout) throws InterruptedException {}

    // Every constructor declares `InterruptedException` or a supertype.
    {
        Thread.sleep(1);
    }

    int handle = open();

    static int open() throws InterruptedException { return 1; }
}
