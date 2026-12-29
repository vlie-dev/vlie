//! tests: J22018 default-before-both-values
//! expect: none
//! preview: true
//! verdict: javac 27.0.1.1 accept h=9b1d0291b2bbf082
class Flags {
    int pick(boolean flag) {
        return switch (flag) {
            case true -> 1;
            default -> 3;
        };
    }

    int first(boolean flag) {
        return switch (flag) {
            default -> 3;
            case true -> 1;
            case false -> 2;
        };
    }
}
