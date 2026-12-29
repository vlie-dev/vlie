//! tests: J23001 static-initializer
//! verdict: javac 27.0.1.1 reject h=94eaa1e1aad80893 compiler.err.unreported.exception.need.to.catch.or.throw@7:20
class Config {
    static int port;

    static {
        port = read();
//~^ J23001 static-initializer
    }

    static int read() throws java.io.IOException { return 8080; }
}
