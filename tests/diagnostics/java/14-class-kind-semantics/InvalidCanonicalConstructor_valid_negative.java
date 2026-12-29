//! tests: J14012 valid-canonical-and-other-constructors
//! expect: none
//! verdict: javac 27.0.1.1 accept h=1818919b39e1ec1e
public record InvalidCanonicalConstructor_valid_negative(int x, String... rest) {
    public InvalidCanonicalConstructor_valid_negative {
        Runnable r = () -> { return; };
    }
    InvalidCanonicalConstructor_valid_negative(int x, int y) {
        this(x + y, "a");
    }
}
record Plain(int x) {
    Plain(int x) { this.x = x; }
}
