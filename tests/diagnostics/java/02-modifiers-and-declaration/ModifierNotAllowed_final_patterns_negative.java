//! tests: J02010 final-pattern-variable
//! expect: none
//! verdict: javac 27.0.1.1 accept h=efe2fb95aa3a2034
record Box(Object value) {}

class Patterns {
    boolean finals(Object o) {
        return o instanceof final String s
                || o instanceof Box(final Integer i)
                || o instanceof Box(final var v)
                || o instanceof Box(final _);
    }

    void cases(Object o) {
        switch (o) {
            case final Integer i -> {}
            case Box(final Long n) -> {}
            case final _ -> {}
        }
    }
}
