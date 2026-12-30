//! tests: J22004 distinct-values
//! expect: none
//! verdict: javac 27.0.1.1 accept h=2ab25c6b43e322ed
class D {
    static final int TWO = 1 + 1;

    int f(int x) {
        switch (x) {
            case 1:
                return 1;
            case TWO:
                return 2;
            case 1 + 2:
                return 3;
            default:
                return 0;
        }
    }
}
