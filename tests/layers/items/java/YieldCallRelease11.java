//! release: 11
class A {
    static int yield(int x) { return x; }
    int f(int x) {
        switch (x) {
            case 0:
                yield(1);
            default:
                return 0;
        }
    }
}
