//! tests: J20003 enhanced-switch-arms-only
//! expect: none
//! verdict: javac 27.0.1.1 accept h=aabc6e3688e0b980
class S {
    sealed interface Shape permits Circle, Square {}
    record Circle() implements Shape {}
    record Square() implements Shape {}
    enum Color { RED, GREEN }
    sealed interface Tag permits Kind {}
    enum Kind implements Tag { A, B }

    int sealedSelector(Shape s) {
        switch (s) {
            case Circle c -> { return 1; }
            case Square q -> { return 2; }
        }
    }

    int totalPattern(Object o) {
        switch (o) {
            case String s -> { return 1; }
            case Object x -> { return 2; }
        }
    }

    int nullLabel(Color c) {
        switch (c) {
            case null -> { return 0; }
            case RED -> { return 1; }
            case GREEN -> { return 2; }
        }
    }

    int selectorTypeOnly(Tag t) {
        switch (t) {
            case Kind.A -> { return 1; }
            case Kind.B -> { return 2; }
        }
    }

    int colonForm(Shape s) {
        switch (s) {
            case Circle c:
                return 1;
            case Square q:
                return 2;
        }
    }
}
