//! release: 25
//! tests: J22003 primitive-pattern-not-dominated
//! preview: true
//! expect: none
//! verdict: javac 25.0.5 accept h=93ade0a5f9161bc0
class PrimitiveSwitchLabelsValid {
    void nonDominated(long l, Integer wi, int x, float f, double d) {
        switch (l) {
            case float v -> {}
            case int i -> {}
            default -> {}
        }
        switch (wi) {
            case int i -> {}
            default -> {}
        }
        switch (wi) {
            case int i -> {}
            case Integer i2 -> {}
        }
        switch (x) {
            case byte b -> {}
            case 5 -> {}
            default -> {}
        }
        switch (f) {
            case 0.0f -> {}
            case -0.0f -> {}
            default -> {}
        }
        switch (d) {
            case 0.0 -> {}
            case -0.0 -> {}
            default -> {}
        }
    }
}
