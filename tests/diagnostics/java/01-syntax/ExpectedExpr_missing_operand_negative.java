//! expect: none
//! tests: J01008 missing-operand
//! tests: J01073 switch-rule-expression
//! verdict: javac 27.0.1.1 accept h=5a689d03d74616f1
class Operands {
    int operands(int x, int[] y) {
        if (x > 0) x = (int) 1L;
        x = x > 0 ? 1 : 2;
        y[0] = 1;
        assert x > 0 : x;
        switch (x) {
            case 1 -> x++;
            case 2 -> use();
            case 3 -> new Object();
            default -> x = 1;
        }
        return switch (x) {
            case 1 -> -1;
            default -> x + 1;
        };
    }

    void use(Object... x) {}
}
