//! tests: J01007 parenthesized-case-constant
//! expect: none
//! verdict: javac 27.0.1.1 accept h=912f9fe70f88f430
class Cases {
    static final int K = 2;

    int run(int i, char c, String s) {
        switch (i) {
            case (4):
                return 1;
            case (K):
                return 2;
            case ((5)):
                return 3;
            case (6), 7:
                return 4;
        }
        switch (c) {
            case ('s'):
                return 5;
        }
        return switch (s) {
            case ("a") -> 6;
            default -> 7;
        };
    }
}
