//! tests: J08032 literal-assigned
//! tests: J08032 invocation-assigned
//! tests: J08032 operator-result-incremented
//! verdict: javac 27.0.1.1 reject h=09ebbf974b845dc3 compiler.err.unexpected.type@11:9 compiler.err.unexpected.type@13:13 compiler.err.unexpected.type@15:12 compiler.err.unexpected.type@17:14
class Counters {
    int next() {
        return 1;
    }

    void run(int x) {
        5 = x;
//~^ J08032 literal-assigned
        next() = 2;
//~^ J08032 invocation-assigned
        (x + 1)++;
//~^ J08032 operator-result-incremented
        --(x * 2);
//~^ J08032 operator-result-incremented
    }
}
