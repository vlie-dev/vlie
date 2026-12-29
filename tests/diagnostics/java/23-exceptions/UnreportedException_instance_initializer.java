//! tests: J23001 instance-initializer-without-constructor
//! verdict: javac 27.0.1.1 reject h=8f81e2874f283716 compiler.err.unreported.exception.need.to.catch.or.throw@7:20
class Cache {
    int size;

    {
        size = load();
//~^ J23001 instance-initializer-without-constructor
    }

    static int load() throws java.io.IOException { return 1; }
}
