//! tests: J23001 enum-constant-constructor
//! verdict: javac 27.0.1.1 reject h=2e74d860adbc0d27 compiler.err.unreported.exception.need.to.catch.or.throw@7:5 compiler.err.unreported.exception.need.to.catch.or.throw@10:9 compiler.err.unreported.exception.need.to.catch.or.throw@12:9
class Failure extends Exception {
}

enum Mode {
    FAST,
//  ^ J23001 enum-constant-constructor
    @Deprecated
    SLOW(1),
//      ^ J23001 enum-constant-constructor
    BODY(2) {
//      ^ J23001 enum-constant-constructor
    };

    Mode() throws Failure {
    }

    Mode(int speed) throws Failure {
    }
}
