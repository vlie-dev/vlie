//! expect: none
//! tests: J01082 pattern-variable-named-when
//! verdict: javac 27.0.1.1 accept h=84bc3a5b1dd9c6c5
class Labels {
    int labels(Object o) {
        return switch (o) {
            case String when when when.isEmpty() -> 1;
            case Integer when -> when;
            case Labels.Nested when -> 2;
            default -> 3;
        };
    }

    void groups(Object o) {
        switch (o) {
            case String when:
                break;
            default:
        }
    }

    static class Nested {}
}
