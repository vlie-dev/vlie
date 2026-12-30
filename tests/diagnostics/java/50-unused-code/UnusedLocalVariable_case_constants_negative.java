//! tests: J50002 case-constant-read
//! enable: J50002, J50003
//! expect: none
//! verdict: javac 27.0.1.1 accept h=69ea42101fa2c6ed
class UnusedLocalVariable_case_constants_negative {
    int statement(int n) {
        final int first = 1;
        final int second = 2;
        switch (n) {
            case first:
            case second:
                return 1;
            default:
                return 0;
        }
    }

    int expression(int n) {
        final int left = 1;
        final int right = 2;
        final int other = 3;
        return switch (n) {
            case left, right -> 1;
            case other -> 2;
            default -> 0;
        };
    }
}
