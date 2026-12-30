//! cst: full
class YieldContext {
    int f(int a) {
        return switch (a) {
            case 1: yield ++a;
            case 2: yield --a;
            default: yield 0;
        };
    }
    void g() {
        int yield = 0;
        yield++;
        yield--;
    }
}
