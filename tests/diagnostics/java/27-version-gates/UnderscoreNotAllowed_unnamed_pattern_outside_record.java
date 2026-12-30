//! tests: J27012 unnamed-pattern-outside-record-pattern
//! verdict: javac 27.0.1.1 reject h=e5f981f6e21807b9 compiler.err.use.of.underscore.not.allowed.non.variable@7:29 compiler.err.use.of.underscore.not.allowed.non.variable@9:39 compiler.err.use.of.underscore.not.allowed.non.variable@11:41 compiler.err.not.exhaustive.statement.details@16:9 compiler.err.use.of.underscore.not.allowed.non.variable@17:18
@interface Marker {}

class Patterns {
    boolean tested(Object o) {
        return o instanceof _
//~^ J27012 unnamed-pattern-outside-record-pattern
                || o instanceof final _
//~^ J27012 unnamed-pattern-outside-record-pattern
                || o instanceof @Marker _;
//~^ J27012 unnamed-pattern-outside-record-pattern
    }

    void matched(Object o) {
        switch (o) {
            case _ -> {}
//~^ J27012 unnamed-pattern-outside-record-pattern
        }
    }
}
