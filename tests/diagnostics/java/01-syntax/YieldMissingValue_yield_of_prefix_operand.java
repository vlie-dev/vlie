//! tests: J01064 yield-of-prefix-operand
//! expect: none
//! verdict: javac 27.0.1.1 accept h=00c84555f0b8b0f6
class YieldPreIncrement {
    int f(int a) {
        return switch (a) {
            case 1:
                yield ++a;
            case 2:
                yield --a;
            default:
                yield 0;
        };
    }
}
