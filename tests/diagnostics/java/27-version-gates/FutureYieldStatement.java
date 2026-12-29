//! tests: J27018 unqualified-yield-call-below-release-14
//! release: 13
//! verdict: javac 27.0.1.1 accept h=29bb84206a078ecf compiler.warn.invalid.yield@8:9
class Steps {
    void yield(int step) {}

    int run() {
        yield(1);
        //~^ J27018 unqualified-yield-call-below-release-14
        return 2;
    }
}
