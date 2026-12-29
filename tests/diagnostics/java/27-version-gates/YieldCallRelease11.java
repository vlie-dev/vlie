//! release: 11
//! verdict: javac 27.0.1.1 accept h=b97236d8350128ff compiler.warn.invalid.yield@8:17
class A {
    static int yield(int x) { return x; }
    int f(int x) {
        switch (x) {
            case 0:
                yield(1);
                //~^ J27018 unqualified-yield-call-below-release-14
            default:
                return 0;
        }
    }
}
