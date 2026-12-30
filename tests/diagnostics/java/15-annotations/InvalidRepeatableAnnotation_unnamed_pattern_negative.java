//! tests: J15003 unnamed-pattern-annotation
//! tests: J15004 unnamed-pattern-annotation
//! tests: J15005 unnamed-pattern-annotation
//! tests: J15006 unnamed-pattern-annotations
//! expect: none
//! verdict: javac 27.0.1.1 accept h=aebdc4e9ad5e3335
@interface Tag {
    String name();
}

@interface Count {
    int value();
}

record Box(Object value) {}

class Patterns {
    boolean discarded(Object o) {
        return o instanceof Box(@Tag _)
                || o instanceof Box(@Count("many") _)
                || o instanceof Box(@String _)
                || o instanceof Box(@Count(1) @Count(2) _);
    }
}
