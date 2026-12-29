//! tests: J21006 final-pattern-variable-assigned
//! verdict: javac 27.0.1.1 reject h=4baccf49e6831a7e compiler.err.cant.assign.val.to.var@8:13 compiler.err.cant.assign.val.to.var@12:13 compiler.err.cant.assign.val.to.var@19:34
record Box(Object value) {}

class Patterns {
    void tested(Object o) {
        if (o instanceof final String s) {
            s = "";
//~^ J21006 final-pattern-variable-assigned
        }
        if (o instanceof Box(@Deprecated final Integer i)) {
            i = 0;
//~^ J21006 final-pattern-variable-assigned
        }
    }

    void matched(Object o) {
        switch (o) {
            case final Long n -> n = 0L;
//~^ J21006 final-pattern-variable-assigned
            default -> {}
        }
    }
}
